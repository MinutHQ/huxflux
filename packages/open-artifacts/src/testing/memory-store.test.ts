import { beforeEach, describe, expect, it } from "vitest"

import type { Caller, FileRef, NewVersion, Space, StoredFile } from "../server/index.ts"
import { MemoryStore } from "./index.ts"

const DAY = 86_400_000
const start = new Date("2027-01-04T09:30:00Z")
const after = (days: number) => new Date(start.getTime() + days * DAY)
const ada: Caller = { person: { id: "ada", name: "Ada" }, actingAs: "person" }
const kim: Caller = { person: { id: "kim", name: "Kim" }, actingAs: "person" }
const acme = { id: "acme", name: "Acme agents" }
const agentOf = ({ person }: Caller, system = acme): Caller =>
  ({ person, actingAs: "agent", agent: { name: "Report agent", system: system.name }, system })

let store: MemoryStore
let space: Space
let keys = 0

beforeEach(async () => {
  store = new MemoryStore([{ id: "team", name: "Team", fileScope: "acme", members: ["ada", "kim"] }])
  const found = await store.getSpace(ada, "team")
  if (!found) throw new Error("Ada can't see the team")
  space = found
})

const version = (id: string, files: StoredFile[], { person }: Caller = ada): NewVersion =>
  ({ id, manifest: new TextEncoder().encode(id), title: id, kind: "html", files, missing: [], by: { person }, createdAt: start })

async function upload(sha256: string, caller: Caller = ada, at = start): Promise<StoredFile> {
  const file: FileRef = { scope: "acme", key: `key${++keys}` }
  await store.startUpload({ file, sha256, caller, at })
  await store.finishUpload(file, 5)
  const [found] = await store.keepFiles({ caller, scope: "acme", sha256: [sha256], at })
  if (!found) throw new Error("The upload isn't there")
  return found
}

async function create(id: string, files: StoredFile[], caller: Caller = ada, key = `create${++keys}`) {
  const input = { space, version: version(id, files, caller), idempotency: { key, request: id } }
  const created = await store.createArtifact(caller, input)
  if (!("artifact" in created)) throw new Error(created.result)
  return created.artifact
}

const add = (artifactId: string, basedOn: string, next: NewVersion) =>
  store.addVersion(ada, { artifactId, basedOn, version: next })
const remove = (artifactId: string, versionId: string, caller: Caller = ada) =>
  store.deleteVersion(caller, { artifactId, versionId, by: { person: caller.person }, at: start })
const isMissing = async (sha256: string, caller: Caller = ada, at = start) =>
  (await store.keepFiles({ caller, scope: "acme", sha256: [sha256], at })).length === 0

describe("publishing", () => {
  it("lets only one of two editors win", async () => {
    const { id } = await create("v1", [])
    const results = await Promise.all([add(id, "v1", version("v2", [])), add(id, "v1", version("v3", []))])
    expect(results.map(({ result }) => result)).toEqual(["added", "conflict"])
    expect(results[1]).toMatchObject({ artifact: { current: "v2" } })
  })

  it("checks what can't change before what can, and asks for files last", async () => {
    const { id } = await create("v1", [])
    await add(id, "v1", version("v2", []))
    await remove(id, "v1")
    const lacking = (name: string) => ({ ...version(name, []), missing: ["page"] })
    expect(await add(id, "other", lacking("v1"))).toEqual({ result: "gone" })
    expect((await add(id, "other", lacking("v2"))).result).toBe("unchanged")
    expect((await add(id, "other", lacking("v3"))).result).toBe("conflict")
    expect(await add(id, "v2", lacking("v3"))).toEqual({ result: "missing_files", sha256: ["page"] })
    expect(await store.getArtifact(ada, id)).toMatchObject({ artifact: { current: "v2" } })
  })

  it("changes nothing when the current version is sent again, and lets a history go back", async () => {
    const { id } = await create("v1", [])
    await add(id, "v1", version("v2", []))
    expect((await add(id, "other", version("v2", []))).result).toBe("unchanged")
    expect((await add(id, "v2", version("v1", []))).result).toBe("added")
    const { items } = await store.listVersions(id, { limit: 9 })
    expect(items.map((item) => [item.id, item.basedOn])).toEqual([["v1", "v2"], ["v2", "v1"], ["v1", null]])
  })

  it("creates one artifact for a key of a person", async () => {
    const { id } = await create("v1", [], ada, "key")
    expect((await create("v1", [], ada, "key")).id).toBe(id)
    expect((await create("v1", [], kim, "key")).id).not.toBe(id)
    await expect(create("v2", [], ada, "key")).rejects.toThrow("key_reused")
    await store.deleteArtifact(ada, { artifactId: id, by: { person: ada.person }, at: start })
    await expect(create("v1", [], ada, "key")).rejects.toThrow("gone")
    await store.forgetDeletedArtifacts(after(1))
    expect((await create("v1", [], ada, "key")).id).not.toBe(id)
  })
})

describe("deleting", () => {
  it("keeps the current version, and never takes a deleted one back", async () => {
    const { id } = await create("v1", [])
    expect((await remove(id, "v1")).result).toBe("is_current")
    await add(id, "v1", version("v2", []))
    expect((await remove(id, "v1")).result).toBe("deleted")
    expect(await store.getManifest(id, "v1")).toBe("deleted")
    expect((await add(id, "v2", version("v1", []))).result).toBe("gone")
    const { items } = await store.listVersions(id, { limit: 9 })
    expect(items.map((item) => item.deleted)).toEqual([false, true])
  })

  it("frees the files that only this version used at once, but not those that someone else sent", async () => {
    const [secret, shared, sent] = [await upload("secret"), await upload("shared"), await upload("sent")]
    const { id } = await create("v1", [secret, shared, sent])
    await add(id, "v1", version("v2", [shared]))
    await upload("sent", kim)
    const deleted = await remove(id, "v1")
    expect(deleted).toEqual({ result: "deleted", unused: [{ scope: "acme", key: secret.key }] })
    expect(await isMissing("secret")).toBe(true)
    expect(await isMissing("shared")).toBe(false)
    expect(await isMissing("sent", kim)).toBe(false)
  })
})

describe("files", () => {
  it("are only there for those who sent them or can read them", async () => {
    const file = await upload("page")
    expect(await isMissing("page", kim)).toBe(true)
    expect(await isMissing("page", agentOf(ada))).toBe(true)
    const { id } = await create("v1", [file])
    expect(await isMissing("page", kim)).toBe(true)
    expect(await isMissing("page", agentOf(ada))).toBe(true)
    store.share(id, "kim", ["read"])
    expect(await isMissing("page", kim)).toBe(false)
    expect(await isMissing("page", agentOf(kim))).toBe(true)
  })

  it("last another day when someone asks for them, in artifacts too", async () => {
    const file = await upload("page")
    expect(await isMissing("page", ada, after(1))).toBe(false)
    expect(await store.markUnusedFiles({ before: after(1), limit: 9 })).toEqual([])
    const { id } = await create("v1", [file])
    expect(await isMissing("page", ada, after(2))).toBe(false)
    expect(await store.deleteArtifact(ada, { artifactId: id, by: { person: ada.person }, at: after(2) })).toEqual({
      result: "deleted", unused: [],
    })
    expect(await store.markUnusedFiles({ before: after(3), limit: 9 })).toHaveLength(1)
    expect(await isMissing("page", ada, after(3))).toBe(true)
  })

  it("are missing if they were cleaned up during a push", async () => {
    const file = await upload("page")
    expect(await store.markUnusedFiles({ before: start, limit: 9 })).toEqual([])
    const unused = await store.markUnusedFiles({ before: after(1), limit: 9 })
    expect(unused).toEqual([{ scope: "acme", key: file.key }])
    await expect(create("v1", [file])).rejects.toThrow("missing_files")
    const again = await upload("page", ada, after(1))
    await store.forgetFiles([...unused, again])
    expect((await create("v1", [again])).current).toBe("v1")
    expect(await store.markUnusedFiles({ before: after(9), limit: 9 })).toEqual([])
  })

  it("are kept once in a scope, and an upload that took too long doesn't count", async () => {
    const first = await upload("page")
    expect((await upload("page", kim)).key).toBe(first.key)
    const late = { scope: "acme", key: "late" }
    await store.startUpload({ file: late, sha256: "late", caller: ada, at: start })
    await store.markUnusedFiles({ before: after(1), limit: 9 })
    expect(await store.finishUpload(late, 5)).toBe("expired")
  })
})

describe("access", () => {
  it("is checked again in the same step as each change", async () => {
    const { id } = await create("v1", [])
    await add(id, "v1", version("v2", []))
    const changes = (caller: Caller) => Promise.all([
      store.addVersion(caller, { artifactId: id, basedOn: "v2", version: version("v3", []) }),
      remove(id, "v1", caller),
      store.deleteArtifact(caller, { artifactId: id, by: { person: caller.person }, at: start }),
    ])
    const refused = (result: string) => [{ result }, { result }, { result }]
    expect(await changes(kim)).toEqual(refused("not_found"))
    store.share(id, "kim", ["read", "use", "comment"], ["read"])
    expect(await changes(kim)).toEqual(refused("not_allowed"))
    store.share(id, "kim", ["read", "write"], ["read"])
    expect(await changes(agentOf(kim))).toEqual(refused("not_allowed"))
    expect((await changes(kim)).map(({ result }) => result)).toEqual(["added", "not_allowed", "not_allowed"])
  })

  it("is closed to agents of other systems, except of the one that pushed it", async () => {
    const pushed = await create("v1", [], agentOf(ada))
    const list = async (caller: Caller) =>
      (await store.listArtifacts(caller, { limit: 9 })).items.map(({ artifact }) => artifact.id)
    expect(await list(agentOf(ada))).toEqual([pushed.id])
    expect(await list(agentOf(ada, { id: "other", name: "Other" }))).toEqual([])
    expect(await list(ada)).toEqual([pushed.id])
    expect(await list(kim)).toEqual([])
    expect(await store.getArtifact(kim, pushed.id)).toBeNull()
    expect(await store.getArtifact(null, pushed.id)).toBeNull()
    store.setPublic(pushed.id, true)
    expect(await store.getArtifact(null, pushed.id)).toMatchObject({ access: { can: ["read"], visibleTo: "public" } })
  })
})

describe("lists", () => {
  it("have pages, the most recently changed first", async () => {
    const { id } = await create("a", [])
    await create("b", [])
    await create("c", [])
    await add(id, "a", version("a2", []))
    const first = await store.listArtifacts(ada, { limit: 2, space: "team" })
    const second = await store.listArtifacts(ada, { limit: 2, cursor: first.next ?? "" })
    expect([...first.items, ...second.items].map(({ artifact }) => artifact.current)).toEqual(["a2", "c", "b"])
    expect(second.next).toBeUndefined()
    await expect(store.listArtifacts(ada, { limit: 2, cursor: "x" })).rejects.toMatchObject({ code: "invalid" })
  })
})
