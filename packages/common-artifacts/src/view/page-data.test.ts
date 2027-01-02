import { afterEach, beforeEach, expect, it, vi } from "vitest"

import { Net, page } from "../client/client.fixture.ts"
import type { Client, RecordPlace } from "../client/index.ts"
import { ArtifactError } from "../errors.ts"
import { PageAnswers, type Message, type PageData, type PageOptions } from "./page-data.ts"

let client: Client
let place: RecordPlace
let data: PageData
let ask: ReturnType<typeof vi.fn<() => Promise<boolean>>>
let heard: Message[]
let answers: PageAnswers
let count = 0

function open(options: Partial<PageOptions> = {}): PageAnswers {
  const me = { id: "p_1", name: "Ada" }
  const collections = { tasks: {}, votes: {} }
  return new PageAnswers(
    { artifactId: place.artifactId, collections, data, can: ["read", "use"], me, ask, ...options },
    (message) => heard.push(message),
  )
}

beforeEach(async () => {
  client = await new Net().client()
  const declared = { tasks: { change: "all" }, votes: {}, hidden: {} } as const
  const { artifact } = await client.publish({ space: "team/1", ...page("1"), data: declared })
  place = { artifactId: artifact.id, collection: "tasks" }
  data = { ...client.data }
  ask = vi.fn(async () => true)
  heard = []
  answers = open()
})
afterEach(() => {
  answers.stop()
  vi.useRealTimers()
})

async function call(method: string, params: object = {}): Promise<unknown> {
  const id = ++count
  await answers.hear({ jsonrpc: "2.0", id, method: `artifacts/${method}`, params })
  const answer = heard.find((message) => message.id === id)
  const { code, data: details } = (answer?.error ?? {}) as { code?: number; data?: { code: string } }
  return answer?.result ?? details?.code ?? code
}
const start = () => call("start", { versions: [1, 2] })
const news = () => heard.filter(({ method }) => method !== undefined).map(({ method, params }) => {
  const { changed = [], removed = [] } = params as { changed?: { value: unknown }[]; removed?: string[] }
  return [String(method).slice("artifacts/data/".length), changed.map(({ value }) => value), removed.length]
})

it("saves for the page, with plain records", async () => {
  await start()
  const added = await call("data/add", { collection: "tasks", value: { a: undefined, b: 1 }, key: "1" }) as { id: string }
  expect(added).toMatchObject({ value: { b: 1 }, rev: 1, createdAt: expect.stringMatching(/Z$/) as string })
  expect(await call("data/add", { collection: "tasks", value: { b: 1 }, key: "1" })).toEqual(added)
  expect(await call("data/list", { collection: "tasks" })).toEqual({ items: [added] })
  expect(await call("data/change", { collection: "tasks", id: added.id, rev: 1, value: 2 })).toMatchObject({ value: 2, rev: 2 })
  expect(await call("data/change", { collection: "tasks", id: added.id, rev: 1, value: 3 })).toBe("conflict")
  expect(await call("data/remove", { collection: "tasks", id: added.id })).toEqual({})
})

it("gives no pictures", async () => {
  const avatar = "https://pictures.example/1.png"
  const by = { person: { id: "p", name: "Kim", avatar }, agent: { name: "Bot", system: "Acme", avatar } }
  data.list = async () => ({ items: [{ id: "r", value: avatar, by, changedBy: by, rev: 1, createdAt: "2027-01-04T09:30:00Z" }] })
  await start()
  const plain = { person: { id: "p", name: "Kim" }, agent: { name: "Bot", system: "Acme" } }
  expect(await call("data/list", { collection: "tasks" }))
    .toEqual({ items: [{ id: "r", value: avatar, by: plain, changedBy: plain, rev: 1, createdAt: "2027-01-04T09:30:00Z" }] })
})

it("only answers what it knows, once the page has started", async () => {
  expect(await call("data/list", { collection: "tasks" })).toBe("invalid")
  expect(await call("start", { versions: [2] })).toBe("invalid")
  await start()
  for (const collection of ["hidden", "toString", "__proto__"]) {
    expect(await call("data/list", { collection }), collection).toBe("not_found")
  }
  for (const method of ["data/delete", "data/toString", "other"]) expect(await call(method, { collection: "tasks" })).toBe(-32601)
  for (const wrong of [{ value: 1 }, { key: "1" }, { key: "1", value: 1n }]) {
    expect(await call("data/add", { collection: "tasks", ...wrong })).toBe("invalid")
  }
  expect(ask).not.toHaveBeenCalled()
  heard = []
  const others = [null, "x", { id: 1 }, { jsonrpc: "2.0", id: 1, method: "ui/open" }, { jsonrpc: "2.0", id: 1, result: {} }, { jsonrpc: "2.0", method: "artifacts/start" }]
  for (const other of others) await answers.hear(other)
  expect(heard).toEqual([])
})

it("asks once before anything is saved, and only then tells the name", async () => {
  let answer = (_: boolean) => {}
  ask.mockImplementation(() => new Promise((resolve) => (answer = resolve)))
  expect(await start()).toEqual({ version: 1, can: ["read", "use"], features: ["data"], me: { id: "p_1" } })
  const adding = Promise.all(["1", "2"].map((key) => call("data/add", { collection: "tasks", value: key, key })))
  expect(await call("data/list", { collection: "tasks" })).toEqual({ items: [] })
  answer(true)
  expect(await adding).toMatchObject([{ value: "1" }, { value: "2" }])
  expect(ask).toHaveBeenCalledTimes(1)
  expect(await start()).toMatchObject({ me: { id: "p_1", name: "Ada" } })
})

it("saves nothing after a no, and doesn't ask again", async () => {
  const { id } = await client.data.add(place, { value: 1 })
  for (const no of [async () => false, () => Promise.reject(new Error("closed"))]) {
    ask = vi.fn(no)
    answers = open()
    await start()
    expect(await call("data/add", { collection: "tasks", value: 1, key: "1" })).toBe("declined")
    expect(await call("data/change", { collection: "tasks", id, rev: 1, value: 2 })).toBe("declined")
    expect(await call("data/remove", { collection: "tasks", id })).toBe("declined")
    expect(ask).toHaveBeenCalledTimes(1)
    expect(await start()).toMatchObject({ me: { id: "p_1" } })
  }
  expect((await client.data.list(place)).items).toMatchObject([{ id, value: 1 }])
  answers = open({ hasAgreed: true })
  expect(await start()).toMatchObject({ me: { name: "Ada" } })
})

it("says when the home can't be reached, and nothing about why", async () => {
  data.list = () => Promise.reject(new TypeError("connect 10.0.0.1"))
  await start()
  expect(await call("data/list", { collection: "tasks" })).toBe("unavailable")
  expect(JSON.stringify(heard)).not.toContain("10.0.0.1")
})

it("stops a page that asks for too much at once", async () => {
  await start()
  data.list = () => new Promise(() => {})
  for (let index = 0; index < 50; index++) void call("data/list", { collection: "tasks", cursor: "1" })
  expect(await call("data/list", { collection: "tasks" })).toBe("rate_limited")
})

it("tells all changes since the list, also those before it follows", async () => {
  await start()
  await call("data/list", { collection: "tasks" })
  const first = await client.data.add(place, { value: "early" })
  await client.data.add({ ...place, collection: "votes" }, { value: "other" })
  vi.useFakeTimers()
  expect(await call("data/follow", { collection: "tasks" })).toEqual({})
  expect(await call("data/follow", { collection: "tasks" })).toEqual({})
  await vi.advanceTimersByTimeAsync(3000)
  expect(news()).toEqual([["changed", ["early"], 0]])
  await client.data.remove(place, first.id)
  await vi.advanceTimersByTimeAsync(3000)
  expect(news()).toEqual([["changed", ["early"], 0], ["changed", [], 1]])
})

it("loses no change if the page lists and follows at once", async () => {
  const { list } = data
  data.list = async (...args) => {
    const result = await list(...args)
    if (args[0].collection === "tasks") await client.data.add(place, { value: "between", key: "once" })
    return result
  }
  await start()
  const [first] = await Promise.all([call("data/list", { collection: "tasks" }), call("data/follow", { collection: "tasks" })])
  expect(first).toEqual({ items: [] })
  await vi.waitFor(() => expect(news()).toEqual([["changed", ["between"], 0]]))
})

it("tells the page to load again if changes are forgotten, and then goes on", async () => {
  const { changes } = data
  const asked: string[] = []
  let fails: unknown[] = [new ArtifactError("gone", ""), new TypeError("offline"), new ArtifactError("internal", "")]
  data.changes = async (at, since) => {
    asked.push(since.after)
    const error = fails.shift()
    if (error) throw error
    return changes(at, since)
  }
  await client.data.add(place, { value: "missed" })
  data.list = async (at, options) => ({ ...(await client.data.list(at, options)), ...(asked.length === 0 && { after: "old" }) })
  await start()
  await call("data/list", { collection: "tasks" })
  vi.useFakeTimers()
  await call("data/follow", { collection: "tasks" })
  await vi.waitFor(() => expect(news()).toEqual([["reload", [], 0]]))
  await client.data.add(place, { value: "new" })
  await vi.advanceTimersByTimeAsync(20_000)
  expect([news()[1], asked[0], new Set(asked.slice(1, 4)).size]).toEqual([["changed", ["new"], 0], "old", 1])
  fails = [new ArtifactError("not_found", "")]
  await client.data.add(place, { value: "x" })
  await vi.advanceTimersByTimeAsync(200_000)
  const { length } = asked
  await vi.advanceTimersByTimeAsync(200_000)
  expect(asked).toHaveLength(length)
})

it("says nothing more once it's stopped, or to a page that was loaded again", async () => {
  const waiting: ((records: { items: [] }) => void)[] = []
  await start()
  data.list = () => new Promise((resolve) => waiting.push(resolve))
  void answers.hear({ jsonrpc: "2.0", id: "old", method: "artifacts/data/list", params: { collection: "tasks", cursor: "1" } })
  await start()
  void answers.hear({ jsonrpc: "2.0", id: "last", method: "artifacts/data/list", params: { collection: "tasks", cursor: "1" } })
  waiting[0]?.({ items: [] })
  await new Promise((resolve) => setImmediate(resolve))
  answers.stop()
  waiting[1]?.({ items: [] })
  await new Promise((resolve) => setImmediate(resolve))
  expect(heard.map(({ id }) => id)).not.toContain("old")
  expect(heard.map(({ id }) => id)).not.toContain("last")
  expect(waiting).toHaveLength(2)
})
