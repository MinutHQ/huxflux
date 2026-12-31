import { beforeEach, expect, it } from "vitest"

import { json, Net, page, why } from "./client.fixture.ts"
import { nameOf, type Client, type RemoteArtifact } from "./index.ts"

let net: Net
let client: Client
let artifact: RemoteArtifact

beforeEach(async () => {
  net = new Net()
  client = await net.client()
  artifact = (await client.publish({ space: "team/1", ...page("1") })).artifact
})

const add = (text: string, key?: string) =>
  client.comments.add(artifact.id, { version: artifact.current, text, ...(key !== undefined && { key }) })

it("adds, lists, changes and deletes comments", async () => {
  const place = { type: "quote", text: "Sales" } as const
  const first = await client.comments.add(artifact.id, { version: artifact.current, text: "a", place })
  expect(first).toMatchObject({ version: artifact.current, text: "a", place, resolved: false, by: { person: { id: artifact.me } } })
  const second = await add("b")
  expect(await client.comments.list(artifact.id)).toEqual({ items: [first, second] })
  expect(await client.comments.change(artifact.id, first.id, { resolved: true })).toEqual({ ...first, resolved: true })
  const edited = await client.comments.change(artifact.id, first.id, { text: "c" })
  expect(edited).toEqual({ ...first, resolved: true, text: "c", editedAt: expect.any(Date) as Date })
  await client.comments.delete(artifact.id, first.id)
  await client.comments.delete(artifact.id, first.id)
  expect((await client.comments.list(artifact.id)).items).toEqual([second])
  expect(await why(client.comments.delete("unknown", first.id))).toBe("not_found")
})

it("goes through all pages", async () => {
  for (let index = 0; index < 51; index++) await add(`${index}`)
  const { next } = await client.comments.list(artifact.id)
  if (next === undefined) throw new Error("There must be a second page")
  expect((await client.comments.list(artifact.id, { cursor: next })).items.map(({ text }) => text)).toEqual(["50"])
})

it("adds a comment once, even if the answer is lost", async () => {
  let isLost = false
  net.after = (answer, request) => {
    if (isLost || request.method !== "POST") return answer
    isLost = true
    throw new TypeError("connection lost")
  }
  await add("a")
  expect((await client.comments.list(artifact.id)).items).toHaveLength(1)
  const saved = await add("b", "my-key")
  expect(await add("b", "my-key")).toEqual(saved)
})

it("names the agent and its person", async () => {
  net.host.store.share(artifact.id, "u-kim", ["read", "comment"], ["read", "comment"])
  const agent = await net.client({ token: "kim-token", actingAs: "agent", agent: "Report agent" })
  const { by } = await agent.comments.add(artifact.id, { version: artifact.current, text: "a" })
  expect(nameOf(by ?? {})).toMatch(/^Report agent, on behalf of /)
})

it("shows a comment without a place that it doesn't know", async () => {
  const comment = { id: "c", version: artifact.current, text: "a", createdAt: "2027-01-04T09:30:00Z" }
  const places = [{ type: "video", at: 3 }, { type: "area", x: 0, y: 0, width: 2, height: 1 }]
  net.instead = ({ url }) => (url.endsWith("/comments") ? json({ items: places.map((place) => ({ ...comment, place })) }) : undefined)
  const { items } = await client.comments.list(artifact.id)
  expect(items.map(({ text, place, resolved }) => [text, place, resolved])).toEqual([["a", undefined, false], ["a", undefined, false]])
})

it("refuses an answer about another comment", async () => {
  const [first, second] = [await add("a"), await add("b")]
  net.instead = ({ method, url }) =>
    method === "PATCH" && url.endsWith(first.id) ? json({ ...second, resolved: true }) : undefined
  expect(await why(client.comments.change(artifact.id, first.id, { resolved: true }))).toBe("wrong_answer")
})
