import { beforeEach, expect, it } from "vitest"

import { json, Net, page, why } from "./client.fixture.ts"
import type { Client, DataNews } from "./index.ts"

let net: Net
let client: Client
let place: { artifactId: string; collection: string }

beforeEach(async () => {
  net = new Net()
  client = await net.client()
  const { artifact } = await client.publish({ space: "team/1", ...page("1"), data: { tasks: { change: "all" } } })
  place = { artifactId: artifact.id, collection: "tasks" }
})

it("adds, lists, changes and removes records", async () => {
  const { after = "" } = await client.data.list(place)
  const first = await client.data.add(place, { value: { a: [1] } })
  expect(first).toMatchObject({ value: { a: [1] }, rev: 1, by: { person: { id: expect.any(String) as string } } })
  const second = await client.data.add(place, { value: null })
  expect((await client.data.list(place)).items).toEqual([first, second])
  const next = await client.data.change(place, { id: first.id, rev: 1, value: 2 })
  expect(next).toEqual({ ...first, value: 2, rev: 2, changedBy: first.by })
  expect(await why(client.data.change(place, { id: first.id, rev: 1, value: 3 }))).toBe("conflict")
  await client.data.remove(place, second.id)
  await client.data.remove(place, second.id)
  expect(await client.data.changes(place, { after })).toEqual({ changed: [next], removed: [second.id], after: expect.any(String) as string })
  expect(await why(client.data.remove({ ...place, collection: "none" }, first.id))).toBe("not_found")
  expect(await why(client.data.remove({ artifactId: "..", collection: "tasks" }, first.id))).toBe("not_found")
})

it("goes through all pages, and tells only on the first where changes start", async () => {
  for (let index = 0; index < 51; index++) await client.data.add(place, { value: index })
  const first = await client.data.list(place)
  const second = await client.data.list(place, first.next === undefined ? {} : { cursor: first.next })
  expect([first.items.length, first.after, second.items.map(({ value }) => value), second.after]).toEqual([50, "51", [50], undefined])
})

it("adds a record once, even if the answer is lost", async () => {
  let isLost = false
  net.after = (answer, request) => {
    if (isLost || request.method !== "POST") return answer
    isLost = true
    throw new TypeError("connection lost")
  }
  await client.data.add(place, { value: 1 })
  expect((await client.data.list(place)).items).toHaveLength(1)
})

it("follows changes until it's stopped, and doesn't hurry a home that answers at once", async () => {
  const { after = "" } = await client.data.list(place)
  const saved = await client.data.add(place, { value: 1 })
  let empty = 0
  net.instead = ({ url }) => (url.includes("/changes") && empty++ < 3 ? json({ changed: [], removed: [], after }) : undefined)
  const heard: DataNews[] = []
  for await (const news of client.data.follow(place, { after })) {
    heard.push(news)
    if (heard.length === 1) await client.data.remove(place, saved.id)
    else break
  }
  expect(heard.map(({ changed, removed }) => [changed.length, removed])).toEqual([[1, []], [0, [saved.id]]])
  expect(net.waits).toEqual([2000, 2000, 2000])
})

it("says when changes were missed", async () => {
  net.instead = ({ url }) => (url.includes("/changes") ? json({ code: "gone" }, 410) : undefined)
  expect(await why(client.data.follow(place, { after: "1" }).next())).toBe("gone")
})

it("refuses wrong records", async () => {
  const record = { id: "r", value: 1, rev: 1, createdAt: "2027-01-04T09:30:00Z" }
  for (const wrong of [{ rev: "1" }, { rev: 1.5 }, { id: ".." }, { createdAt: "x" }]) {
    net.instead = ({ method }) => (method === "POST" ? json({ ...record, ...wrong }) : undefined)
    expect(await why(client.data.add(place, { value: 1 })), JSON.stringify(wrong)).toBe("wrong_answer")
  }
  net.instead = ({ method }) => (method === "PUT" ? json(record) : undefined)
  expect(await why(client.data.change(place, { id: "other", rev: 1, value: 1 }))).toBe("wrong_answer")
})
