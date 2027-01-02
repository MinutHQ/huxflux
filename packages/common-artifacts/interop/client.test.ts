import { afterEach, beforeEach, describe, expect, it } from "vitest"

import { createClient, discover, nameOf, type Client, type ClientOptions, type Fetch, type Home } from "../src/client/index.ts"
import { server } from "./server.ts"

const { token, space } = server.person
const text = "F\u00f6r alla \u{1f33b}"
const page = (content: string, title = "Sales") => ({ title, text, files: [{ path: "index.html", content }, { path: "empty.txt", content: "" }] })
const codeOf = (attempt: Promise<unknown>): Promise<string> => attempt.then(
  () => "nothing went wrong",
  (error: { code?: string; why?: string }) => error.code ?? error.why ?? String(error),
)
const textOf = (content: ReadableStream<Uint8Array>) => new Response(content as ReadableStream<Uint8Array<ArrayBuffer>>).text()

let home: Home
let person: Client
let created: string[] = []

const clientWith = (change: Partial<ClientOptions> = {}): Client =>
  createClient({ home, fetch, token, actingAs: "person", wait: async () => {}, ...change })

async function publishNew(client: Client, content: string, key: string = crypto.randomUUID()) {
  const saved = await client.publish({ space, key, ...page(content) })
  created.push(saved.artifact.id)
  return saved
}

beforeEach(async () => {
  home = await discover(server.address, { fetch })
  person = clientWith()
})

afterEach(async () => {
  for (const id of new Set(created)) await person.deleteArtifact(id)
  created = []
})

describe("the client and this server", () => {
  it("agree on who is connected, and where they can publish", async () => {
    expect((await person.me()).name).not.toBe("")
    expect((await person.listSpaces()).items).toContainEqual(expect.objectContaining({ id: space, canPush: true }))
    expect(await codeOf(clientWith({ token: "wrong" }).me())).toBe("not_signed_in")
    expect(await codeOf(createClient({ home, fetch, actingAs: "person" }).list())).toBe("not_signed_in")
  })

  it("publish, list and read", async () => {
    const { result, artifact } = await publishNew(person, "<p>1")
    expect(result).toBe("created")
    expect(artifact).toMatchObject({ title: "Sales", kind: "html", space })
    expect(artifact.updatedBy?.person?.id).toBe(artifact.me)
    const next = await person.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2", "Next") })
    expect([next.result, next.artifact.title]).toEqual(["added", "Next"])
    const again = await person.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2", "Next") })
    expect(again.result).toBe("unchanged")

    expect((await person.list({ space })).items.map(({ id }) => id)).toContain(artifact.id)
    const { items } = await person.listVersions(artifact.id)
    expect(items.map(({ id, basedOn }) => [id, basedOn])).toEqual([[next.artifact.current, artifact.current], [artifact.current, null]])
    const { manifest } = await person.readVersion(artifact.id, artifact.current)
    expect(manifest.text).toBe(text)
    const contents = manifest.files.map(async (file) => [file.path, await textOf(await person.openFile(artifact.id, file))])
    expect(Object.fromEntries(await Promise.all(contents))).toEqual({ "index.html": "<p>1", "empty.txt": "" })
  })

  it("only send what is new, and notice what has changed", async () => {
    const { artifact } = await publishNew(person, "<p>1")
    const same = await person.get(artifact.id)
    expect(await person.refresh(same)).toBe(same)
    const sent: string[] = []
    const watching: Fetch = (address, init) => {
      if (init.method === "PUT") sent.push(address)
      return fetch(address, init)
    }
    await clientWith({ fetch: watching }).publish({ artifact: artifact.id, basedOn: artifact.current, ...page(`<p>${crypto.randomUUID()}`) })
    expect(sent).toHaveLength(1)
    expect((await person.refresh(same)).current).not.toBe(artifact.current)
  })

  it("show an agent as one that works for a person", async () => {
    const agent = clientWith({ actingAs: "agent", agent: "R\u00e9port agent" })
    const { artifact } = await publishNew(agent, "<p>1")
    const { person: { name } = { name: "" }, agent: by } = artifact.updatedBy ?? {}
    expect([by?.name, nameOf(artifact.updatedBy ?? {})]).toEqual(["R\u00e9port agent", `R\u00e9port agent, on behalf of ${name}`])
    const next = await agent.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2", "Next") })
    expect((await agent.get(artifact.id)).current).toBe(next.artifact.current)
  })

  it("comment, if the server has comments", async ({ skip }) => {
    if (!home.features.includes("comments")) skip()
    const { artifact } = await publishNew(person, "<p>1")
    const place = { type: "area", x: 0.25, y: 0, width: 0.5, height: 1 } as const
    const comment = await person.comments.add(artifact.id, { version: artifact.current, text, place })
    expect(comment).toMatchObject({ version: artifact.current, text, place, resolved: false, by: { person: { id: artifact.me } } })
    expect((await person.comments.change(artifact.id, comment.id, { text: "New", resolved: true })).editedAt).toBeInstanceOf(Date)
    expect((await person.comments.list(artifact.id)).items).toMatchObject([{ id: comment.id, text: "New", resolved: true }])
    await person.comments.delete(artifact.id, comment.id)
    await person.comments.delete(artifact.id, comment.id)
    expect(await person.comments.list(artifact.id)).toEqual({ items: [] })
  })

  it("save what a page keeps, if the server can", async ({ skip }) => {
    if (!home.features.includes("data")) skip()
    const { artifact } = await person.publish({ space, ...page("<p>1"), data: { tasks: { change: "all" } } })
    created.push(artifact.id)
    const place = { artifactId: artifact.id, collection: "tasks" }
    const { after = "" } = await person.data.list(place)
    const saved = await person.data.add(place, { value: { text, done: false } })
    expect(saved).toMatchObject({ value: { text, done: false }, rev: 1, by: { person: { id: artifact.me } } })
    const next = await person.data.change(place, { id: saved.id, rev: 1, value: null })
    expect([next.value, next.rev]).toEqual([null, 2])
    expect(await codeOf(person.data.change(place, { id: saved.id, rev: 1, value: 1 }))).toBe("conflict")
    const { value: news } = await person.data.follow(place, { after }).next()
    expect(news?.changed).toEqual([next])
    await person.data.remove(place, saved.id)
    await person.data.remove(place, saved.id)
    expect((await person.data.changes(place, { after: news?.after ?? "" })).removed).toEqual([saved.id])
    expect((await person.data.list(place)).items).toEqual([])
  })

  it("agree on refusals", async () => {
    const { artifact } = await publishNew(person, "<p>1")
    const { artifact: next } = await person.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2") })
    await expect(person.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>3") }))
      .rejects.toMatchObject({ code: "conflict", details: { current: next.current, updatedBy: { person: { id: next.me } } } })
    const unknown = { path: "a.txt", type: "text/plain", size: 1, sha256: "a".repeat(64) }
    expect(await codeOf(person.publish({ space, title: "A", text: "A", files: [unknown] }))).toBe("missing_files")
    expect(await codeOf(person.deleteVersion(artifact.id, next.current))).toBe("conflict")
    await person.deleteVersion(artifact.id, artifact.current)
    expect(await codeOf(person.readVersion(artifact.id, artifact.current))).toBe("gone")
    expect(await codeOf(person.get("never-made"))).toBe("not_found")
    expect(await codeOf(person.list({ space: "never-made" }))).toBe("not_found")
    expect(await codeOf(person.list({ cursor: "never made" }))).toBe("invalid")
    await person.deleteArtifact(artifact.id)
    await person.deleteArtifact(artifact.id)
    expect(await codeOf(person.get(artifact.id))).toBe("gone")
    expect(await codeOf(person.publish({ artifact: artifact.id, basedOn: next.current, ...page("<p>4") }))).toBe("gone")
  })

  it.each(["before", "after"])("survive a connection that is lost %s any request arrives", async (when) => {
    for (let lost = 1; lost <= 4; lost++) {
      let count = 0
      const flaky: Fetch = async (address, init) => {
        const isLost = ++count === lost
        if (isLost && when === "before") throw new TypeError("connection lost")
        const answer = await fetch(address, init)
        if (!isLost) return answer
        await answer.arrayBuffer()
        throw new TypeError("connection lost")
      }
      const client = clientWith({ fetch: flaky })
      const { artifact } = await publishNew(client, `<p>${crypto.randomUUID()}`)
      expect((await person.listVersions(artifact.id)).items).toHaveLength(1)
      count = 0
      await client.publish({ artifact: artifact.id, basedOn: artifact.current, ...page(`<p>${crypto.randomUUID()}`) })
      expect((await person.listVersions(artifact.id)).items).toHaveLength(2)
    }
  })

  it("don't take a lost answer for a conflict if somebody else published right after", async () => {
    const { artifact } = await publishNew(person, "<p>1")
    let isLost = false
    const flaky: Fetch = async (address, init) => {
      const answer = await fetch(address, init)
      if (isLost || init.method !== "POST" || !address.endsWith("/versions")) return answer
      isLost = true
      const { current } = await answer.json() as { current: string }
      await person.publish({ artifact: artifact.id, basedOn: current, ...page("<p>3", "Later") })
      throw new TypeError("connection lost")
    }
    const saved = await clientWith({ fetch: flaky }).publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2") })
    expect([saved.result, saved.artifact.title]).toEqual(["added", "Later"])
  })

  it("continue later with the same key", async () => {
    const key = crypto.randomUUID()
    const unlucky: Fetch = async (address, init) => {
      const answer = await fetch(address, init)
      if (!address.endsWith("/artifacts")) return answer
      await answer.arrayBuffer()
      throw new TypeError("connection lost")
    }
    expect(await codeOf(publishNew(clientWith({ fetch: unlucky }), "<p>1", key))).toBe("unreachable")
    expect((await publishNew(person, "<p>1", key)).result).toBe("repeated")
    expect(await codeOf(publishNew(person, "<p>2", key))).toBe("invalid")
  })
})
