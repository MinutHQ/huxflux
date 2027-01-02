import { beforeEach, describe, expect, it } from "vitest"

import { makeManifest, sha256, type PackedFile } from "../format/index.ts"
import type { MemoryHostOptions } from "../testing/index.ts"
import { createArtifacts, type Artifacts } from "./index.ts"
import { ada, agentOf, all, DAY, kim, newHost, page, refusal } from "./server.fixture.ts"

let parts: ReturnType<typeof newHost>
let artifacts: Artifacts

function start(options: Partial<MemoryHostOptions<unknown>> = {}) {
  parts = newHost(options)
  artifacts = createArtifacts(parts.host)
}
beforeEach(() => start())

const hashOf = (text: string) => sha256(new TextEncoder().encode(text))
const packed = (path: string, text: string): PackedFile =>
  ({ path, type: "text/plain", size: text.length, sha256: hashOf(text) })
const manifestOf = (...files: PackedFile[]) => makeManifest({ title: "A", text: "A", files }).bytes
const stream = (text: string): ReadableStream<Uint8Array> => new Blob([text]).stream()
const textOf = (content: ReadableStream<Uint8Array>) =>
  new Response(content as ReadableStream<Uint8Array<ArrayBuffer>>).text()
const upload = (text: string, caller = ada) => artifacts.upload(caller, { space: "team" }, { sha256: hashOf(text) }, stream(text))
const publish = async (caller = ada) => (await artifacts.publish(caller, { space: "team", ...page })).artifact
const nextVersion = (artifact: string, basedOn: string, text: string, caller = ada) =>
  artifacts.publish(caller, { artifact, basedOn, ...page, files: [{ path: "index.html", content: text }] })

describe("publishing", () => {
  it("saves everything in one call, and returns the home's own IDs", async () => {
    const { result, artifact } = await artifacts.publish(agentOf(ada), { space: "team", ...page })
    expect(result).toBe("created")
    expect(artifact).toMatchObject({
      space: "team", title: "Sales", kind: "html", owner: ada.person, access: { can: all, agents: all },
      updatedBy: { person: ada.person, agent: { id: "own-7", name: "Helper" } },
      url: `https://memory.example/a/${artifact.id}`,
    })
    const { manifest } = await artifacts.readVersion(ada, artifact.id, artifact.current)
    const file = await artifacts.openFile(ada, artifact.id, manifest.files[0]?.sha256 ?? "")
    expect(await textOf(await file.read())).toBe("<p>1")
  })

  it("sends only new files, and takes over those of the version before", async () => {
    const { id, current } = await publish()
    const { manifest } = await artifacts.readVersion(ada, id, current)
    const files = [...manifest.files, { path: "new.txt", content: "new" }]
    await artifacts.publish(ada, { artifact: id, basedOn: current, title: "B", text: "B", files })
    expect(parts.host.files.count).toBe(2)
    const unknown = [packed("index.html", "nobody has this")]
    await expect(artifacts.publish(ada, { space: "team", title: "C", text: "C", files: unknown }))
      .rejects.toMatchObject({ code: "missing_files", details: { sha256: [hashOf("nobody has this")] } })
  })

  it("tells an editor who was faster, so that nothing is overwritten", async () => {
    const { id, current } = await publish()
    parts.host.store.share(id, "u-kim", all)
    const { artifact } = await nextVersion(id, current, "kim's", kim)
    await expect(nextVersion(id, current, "ada's")).rejects.toMatchObject({
      code: "conflict", details: { current: artifact.current, updatedBy: { person: kim.person } },
    })
    expect((await nextVersion(id, current, "kim's")).result).toBe("unchanged")
    expect((await nextVersion(id, artifact.current, "ada's")).result).toBe("added")
  })

  it("lets someone change an artifact in a space that they can't use", async () => {
    const { artifact } = await artifacts.publish(ada, { space: "private", ...page })
    parts.host.store.share(artifact.id, "u-kim", all)
    expect((await nextVersion(artifact.id, artifact.current, "kim's", kim)).result).toBe("added")
    expect(await refusal(artifacts.publish(kim, { space: "private", ...page }))).toBe("not_found")
  })

  it("creates one artifact for a key, and shows it only to those who may see it", async () => {
    await upload("a")
    const made = { space: "team", manifest: manifestOf(packed("a", "a")), key: "a b" }
    const first = await artifacts.create(ada, made)
    expect(await artifacts.create(ada, made)).toEqual({ ...first, result: "repeated" })
    expect(await refusal(artifacts.create(ada, { ...made, space: "private" }))).toBe("invalid")
    for (const key of ["", "é", "a".repeat(256), "a\n"]) {
      expect(await refusal(artifacts.create(ada, { ...made, key })), key).toBe("invalid")
    }
    const { store } = parts.host
    const repeat = store.createArtifact.bind(store)
    store.createArtifact = async (caller, request) => {
      const created = await repeat(caller, request)
      return "access" in created ? { ...created, access: { ...created.access, can: [] } } : created
    }
    expect(await refusal(artifacts.create(ada, made))).toBe("not_found")
  })

  it("says no for each limit before anything is saved", async () => {
    const limits = { fileBytes: 4, versionBytes: 6, files: 2, manifestBytes: 700 }
    start({ limits })
    const create = (...files: PackedFile[]) => refusal(artifacts.create(ada, { space: "team", manifest: manifestOf(...files), key: "k" }))
    expect(await create(packed("a", "12345"))).toBe("too_large")
    expect(await create(packed("a", "1234"), packed("b", "123"))).toBe("too_large")
    expect(await create(packed("a", "1"), packed("b", "2"), packed("c", "3"))).toBe("too_large")
    expect(await create(packed("a".repeat(600), "1"))).toBe("too_large")
    expect(await create(packed("a", "1234"), packed("b", "12"))).toBe("missing_files")
    expect(await refusal(artifacts.missing(ada, { space: "team" }, ["1", "2", "3"].map(hashOf)))).toBe("too_large")
    expect(await refusal(artifacts.publish(ada, { space: "team", title: "a", text: "a", files: [{ path: "a", content: "12345" }] }))).toBe("too_large")
    expect(parts.host.files.count).toBe(0)
  })

  it("refuses a manifest with the wrong size of a file", async () => {
    await upload("abc")
    const manifest = manifestOf({ ...packed("a", "abc"), size: 2 })
    await expect(artifacts.create(ada, { space: "team", manifest, key: "k" })).rejects.toThrow("a has 3 bytes instead of 2")
  })

  it("gives a database no letters that it can't save", async () => {
    const { artifact } = await artifacts.publish(ada, { space: "team", ...page, title: " a\u0000b\n" })
    expect(artifact.title).toBe("a b")
    for (const id of ["a\u0000", "\ud800", ""]) {
      expect(await refusal(artifacts.get(ada, id))).toBe("not_found")
      expect(await refusal(artifacts.missing(ada, { space: id }, []))).toBe("not_found")
      expect(await refusal(artifacts.list(ada, { space: id }))).toBe("not_found")
    }
    expect(await refusal(artifacts.list(ada, { cursor: "a\u0000" }))).toBe("invalid")
  })
})

describe("access", () => {
  it("is asked for in every function, and nothing says that a hidden artifact exists", async () => {
    const { id, current } = await publish()
    const file = hashOf("<p>1")
    const attempts = (caller: typeof ada) => Promise.all([
      artifacts.get(caller, id), artifacts.listVersions(caller, id), artifacts.readVersion(caller, id, current),
      artifacts.openFile(caller, id, file), nextVersion(id, current, "x", caller),
      artifacts.deleteVersion(caller, id, current), artifacts.deleteArtifact(caller, id),
    ].map(refusal))
    expect(new Set(await attempts(kim))).toEqual(new Set(["not_found"]))
    // A home that forgets to look at the rights itself.
    const { store } = parts.host
    const access = { can: all, agents: [], visibleTo: "public" as const, mayDelete: { artifact: true, versions: true } }
    const found = await store.getArtifact(ada, id)
    if (found?.result !== "found") throw new Error("It must be there")
    store.getArtifact = async () => ({ ...found, access })
    store.listArtifacts = async () => ({ items: [{ ...found, access }] })
    expect(new Set(await attempts(agentOf(ada)))).toEqual(new Set(["not_found"]))
    expect((await artifacts.list(agentOf(ada))).items).toEqual([])
    store.getArtifact = async () => ({ ...found, access: { ...access, agents: ["read"] } })
    expect((await attempts(agentOf(ada))).slice(4)).toEqual(["not_allowed", "not_allowed", "not_allowed"])
    store.getArtifact = async () => ({ ...found, access: { ...access, can: ["read"], agents: all } })
    expect((await artifacts.get(agentOf(ada), id)).access.agents).toEqual(["read"])
    expect((await artifacts.get(null, id)).id).toBe(id)
    store.getArtifact = async () => ({ ...found, access: { ...access, visibleTo: "shared" } })
    expect(await refusal(artifacts.get(null, id))).toBe("not_found")
  })

  it("is only given for the exact ID", async () => {
    const { id } = await publish()
    const { store } = parts.host
    const get = store.getArtifact.bind(store)
    store.getArtifact = (viewer, asked) => get(viewer, asked.toLowerCase())
    expect(await refusal(artifacts.get(ada, id.toUpperCase()))).toBe("not_found")
    expect((await artifacts.get(ada, id)).id).toBe(id)
  })

  it("to delete is separate from access to change", async () => {
    const { id, current } = await publish()
    parts.host.store.share(id, "u-kim", all)
    await nextVersion(id, current, "2", kim)
    expect(await refusal(artifacts.deleteVersion(kim, id, current))).toBe("not_allowed")
    expect(await refusal(artifacts.deleteArtifact(kim, id))).toBe("not_allowed")
  })

  it("can be refused by the home in the same step as the change", async () => {
    const { id, current } = await publish()
    const { store } = parts.host
    store.createArtifact = async () => ({ result: "not_allowed" })
    store.addVersion = async () => ({ result: "not_found" })
    store.deleteVersion = async () => ({ result: "not_allowed" })
    store.deleteArtifact = async () => ({ result: "not_found" })
    expect(await refusal(publish())).toBe("not_allowed")
    expect(await refusal(nextVersion(id, current, "2"))).toBe("not_found")
    expect(await refusal(artifacts.deleteVersion(ada, id, current))).toBe("not_allowed")
    expect(await refusal(artifacts.deleteArtifact(ada, id))).toBe("not_found")
  })
})

describe("deleting", () => {
  it("erases a version and its files at once, but never the current one", async () => {
    const { id, current } = await publish()
    await expect(artifacts.deleteVersion(ada, id, current)).rejects.toMatchObject({ code: "conflict", details: { current } })
    const { artifact } = await nextVersion(id, current, "clean")
    await artifacts.deleteVersion(ada, id, current)
    await artifacts.deleteVersion(ada, id, current)
    expect(parts.host.files.count).toBe(1)
    expect(await refusal(artifacts.readVersion(ada, id, current))).toBe("gone")
    expect(await refusal(nextVersion(id, artifact.current, "<p>1"))).toBe("gone")
    expect(await refusal(artifacts.deleteVersion(ada, id, hashOf("other")))).toBe("not_found")
  })

  it("tells only those who created or deleted an artifact that it's gone", async () => {
    const { id } = await publish()
    parts.host.store.share(id, "u-kim", all)
    await artifacts.deleteArtifact(ada, id)
    await artifacts.deleteArtifact(ada, id)
    expect(await refusal(artifacts.get(ada, id))).toBe("gone")
    expect(await refusal(artifacts.get(kim, id))).toBe("not_found")
    expect(await refusal(artifacts.get(agentOf(ada), id))).toBe("not_found")
    expect(await refusal(artifacts.get(null, id))).toBe("not_found")
    expect(await refusal(artifacts.deleteArtifact(kim, id))).toBe("not_found")
  })

  it("during a push isn't told to those who may not know it", async () => {
    const { id, current } = await publish()
    const { store } = parts.host
    store.share(id, "u-kim", all)
    const add = store.addVersion.bind(store)
    store.addVersion = async (caller, addition) => {
      await artifacts.deleteArtifact(ada, id)
      return add(caller, addition)
    }
    expect(await refusal(nextVersion(id, current, "2", kim))).toBe("not_found")
    expect(await refusal(nextVersion(id, current, "2"))).toBe("gone")
  })

  it("is done even if the storage fails, and cleaning up tries again", async () => {
    const { id } = await publish()
    const { files } = parts.host
    const remove = files.delete.bind(files)
    files.delete = () => Promise.reject(new Error("storage is down"))
    await artifacts.deleteArtifact(ada, id)
    expect(parts.errors).toEqual([new Error("storage is down")])
    expect(await artifacts.cleanUp()).toEqual({ deletedFiles: 0 })
    files.delete = remove
    expect(await artifacts.cleanUp()).toEqual({ deletedFiles: 1 })
    expect(files.count).toBe(0)
  })
})

describe("files", () => {
  it("that others have are missing, so that nobody finds out about them", async () => {
    await upload("secret")
    const ask = (caller: typeof ada) => artifacts.missing(caller, { space: "team" }, [hashOf("secret"), hashOf("b"), hashOf("b")])
    expect(await ask(ada)).toEqual([hashOf("b")])
    expect(await ask(kim)).toEqual([hashOf("secret"), hashOf("b")])
    const manifest = manifestOf(packed("a", "secret"))
    await expect(artifacts.create(kim, { space: "team", manifest, key: "k" }))
      .rejects.toMatchObject({ code: "missing_files", details: { sha256: [hashOf("secret")] } })
    expect(await refusal(artifacts.missing(ada, { space: "team" }, ["ABC"]))).toBe("invalid")
  })

  it("leave nothing behind if something is wrong with them", async () => {
    const send = (file: { sha256: string; size?: number }, content = stream("abc")) =>
      refusal(artifacts.upload(ada, { space: "team" }, file, content))
    const broken = new ReadableStream<Uint8Array>({ pull: (controller) => controller.error(new Error("reset")) })
    expect(await send({ sha256: hashOf("other") })).toBe("invalid")
    expect(await send({ sha256: hashOf("abc"), size: 4 })).toBe("invalid")
    expect(await send({ sha256: hashOf("abc"), size: 51 << 20 })).toBe("too_large")
    expect(await send({ sha256: hashOf("abc") }, broken)).toBe("invalid")
    expect(await artifacts.missing(ada, { space: "team" }, [hashOf("abc")])).toHaveLength(1)
    parts.clock.now = new Date(parts.clock.now.getTime() + 2 * DAY)
    expect([parts.host.files.count, await artifacts.cleanUp()]).toEqual([0, { deletedFiles: 0 }])
  })

  it("only count as saved if the storage has read all of it", async () => {
    const { files } = parts.host
    files.put = async (_, body) => { await body.getReader().read() }
    expect(await refusal(upload("abc"))).toContain("didn't read the whole file")
    files.put = async (_, body) => {
      const reader = body.getReader()
      try { while (!(await reader.read()).done); } catch { throw new Error("upload failed") }
    }
    expect(await refusal(artifacts.upload(ada, { space: "team" }, { sha256: hashOf("x") }, stream("abc")))).toBe("invalid")
    expect(await artifacts.missing(ada, { space: "team" }, [hashOf("abc")])).toHaveLength(1)
  })

  it("are there once, and are cleaned up a day after nobody asked for them", async () => {
    await Promise.all([upload("abc"), upload("abc"), upload("abc", kim)])
    expect(parts.host.files.count).toBe(1)
    const later = (days: number) => { parts.clock.now = new Date(parts.clock.now.getTime() + days * DAY) }
    later(0.9)
    expect(await artifacts.missing(ada, { space: "team" }, [hashOf("abc")])).toEqual([])
    later(0.9)
    expect(await artifacts.cleanUp()).toEqual({ deletedFiles: 0 })
    later(0.2)
    expect(await artifacts.cleanUp()).toEqual({ deletedFiles: 1 })
  })

  it("are cleaned up in several steps, without trying a broken one forever", async () => {
    for (let index = 0; index < 120; index++) await upload(`file ${index}`)
    const { files } = parts.host
    const remove = files.delete.bind(files)
    let first: string | undefined
    files.delete = (file) => file.key === (first ??= file.key) ? Promise.reject(new Error("broken")) : remove(file)
    parts.clock.now = new Date(parts.clock.now.getTime() + 2 * DAY)
    expect(await artifacts.cleanUp()).toEqual({ deletedFiles: 119 })
    expect(parts.errors).toHaveLength(1)
    files.delete = remove
    expect(await artifacts.cleanUp()).toEqual({ deletedFiles: 1 })
    expect(files.count).toBe(0)
  })

  it("that the storage has lost are an error of the home, not of the reader", async () => {
    const { id } = await publish()
    parts.host.files.get = async () => null
    const file = await artifacts.openFile(ada, id, hashOf("<p>1"))
    expect(await refusal(file.read())).toContain("not in the storage")
  })
})
