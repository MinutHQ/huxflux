import { readFileSync } from "node:fs"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { ArtifactError } from "../errors.ts"
import type { Collection } from "../format/index.ts"
import { createArtifacts, type Action, type Artifacts, type Caller, type RecordRow } from "./index.ts"
import { mayAdd, mayChange, mayRemove, maySee } from "./record-rules.ts"
import { ada, agentOf, DAY, kim, newHost, page, refusal } from "./server.fixture.ts"

const data: Record<string, Collection> = {
  votes: { onePerPerson: true }, tasks: { change: "all" }, answers: { see: "own" }, news: { add: "write" },
}
let parts: ReturnType<typeof newHost>
let artifacts: Artifacts
let artifactId: string
let current: string

beforeEach(async () => {
  parts = newHost()
  artifacts = createArtifacts(parts.host)
  const { artifact } = await artifacts.publish(ada, { space: "team", ...page, data })
  artifactId = artifact.id
  current = artifact.current
  parts.host.store.share(artifactId, kim.person.id, ["read", "use"])
})
afterEach(() => void vi.useRealTimers())

const at = (collection: string) => ({ artifactId, collection })
const add = async (who: Caller, collection: string, value: unknown = "a"): Promise<RecordRow> =>
  (await artifacts.addRecord(who, at(collection), { value })).record
const valuesFor = async (who: Caller, collection: string) =>
  (await artifacts.listRecords(who, at(collection))).items.map(({ value }) => value)
const fine = "nothing was refused"

it("has the same rules as every other library", () => {
  interface Case {
    about: string
    collection: Collection
    asks: { person: string; agent: boolean; can: Action[] }
    record: { person: string; agent: boolean; own: boolean }
    add: string; see: boolean; change: string; remove: string
  }
  const file = new URL("../../../../crates/commonartifacts/examples/records.json", import.meta.url)
  const { cases } = JSON.parse(readFileSync(file, "utf8")) as { cases: Case[] }
  expect(cases.length).toBeGreaterThan(15)
  for (const { about, collection, asks, record, ...expected } of cases) {
    const person = { id: asks.person, name: "" }
    const caller: Caller = asks.agent ? { person, actingAs: "agent", agent: { name: "" } } : { person, actingAs: "person" }
    const by = { person: { id: record.person, name: "" }, ...(record.agent && { agent: { name: "" } }) }
    const [actor, kept] = [{ caller, rights: asks.can }, { by, isPrivate: record.own }]
    expect({
      add: mayAdd(collection, actor) ? "ok" : "not_allowed", see: maySee(collection, actor, kept),
      change: mayChange(collection, actor, kept), remove: mayRemove(collection, actor, kept),
    }, about).toEqual(expected)
  }
})

describe("records", () => {
  it("are only in collections of the current version", async () => {
    await add(ada, "tasks")
    for (const name of ["none", "toString", "__proto__", ""]) {
      expect(await refusal(artifacts.listRecords(ada, at(name))), name).toBe("not_found")
    }
    const next = await artifacts.publish(ada, { artifact: artifactId, basedOn: current, ...page })
    expect(await refusal(artifacts.listRecords(ada, at("tasks")))).toBe("not_found")
    await artifacts.publish(ada, { artifact: artifactId, basedOn: next.artifact.current, ...page, title: "3", data })
    expect(await valuesFor(ada, "tasks")).toEqual(["a"])
  })

  it("stay private if a later version opens the collection, also a changed one", async () => {
    await add(kim, "answers", "secret")
    const open = async (basedOn: string, title: string, see: "all" | "own") => (await artifacts.publish(ada, {
      artifact: artifactId, basedOn, ...page, title, data: { answers: { see }, tasks: { see } },
    })).artifact.current
    const early = await add(kim, "tasks", "early")
    const closed = await open(current, "closed", "own")
    await artifacts.changeRecord(kim, at("tasks"), { id: early.id, rev: 1, value: "promised" })
    await open(closed, "open", "all")
    await add(kim, "answers", "public")
    parts.host.store.share(artifactId, "u-lee", ["read"])
    const lee: Caller = { person: { id: "u-lee", name: "Lee" }, actingAs: "person" }
    expect([await valuesFor(lee, "answers"), await valuesFor(lee, "tasks")]).toEqual([["public"], []])
    const [secret] = (await artifacts.listRecords(kim, at("answers"))).items
    await artifacts.changeRecord(kim, at("answers"), { id: secret?.id ?? "", rev: 1, value: "secret" })
    expect(await valuesFor(lee, "answers")).toEqual(["public"])
    expect([await valuesFor(ada, "answers"), await valuesFor(kim, "tasks")]).toEqual([["secret", "public"], ["promised"]])
  })

  it("follow the rules for whoever asks", async () => {
    const [mine, theirs] = [await add(ada, "tasks", "ada"), await add(kim, "answers", "kim")]
    expect(await refusal(add(kim, "news"))).toBe("not_allowed")
    expect((await artifacts.changeRecord(kim, at("tasks"), { id: mine.id, rev: 1, value: "b" })))
      .toMatchObject({ rev: 2, by: { person: { id: ada.person.id } }, changedBy: { person: { id: kim.person.id } } })
    expect(await refusal(artifacts.removeRecord(kim, at("tasks"), mine.id))).toBe("not_allowed")
    expect(await refusal(artifacts.changeRecord(ada, at("answers"), { id: theirs.id, rev: 1, value: "b" }))).toBe("not_allowed")
    expect(await valuesFor(agentOf(ada), "answers")).toEqual([])
    expect(await refusal(artifacts.removeRecord(agentOf(kim), at("answers"), theirs.id))).toBe("not_found")
    expect(await refusal(artifacts.removeRecord(ada, at("answers"), theirs.id))).toBe(fine)
  })

  it("give a token no more than it allows", async () => {
    const reader: Caller = { ...ada, scopes: ["read", "use"] }
    expect(await refusal(add(reader, "news"))).toBe("not_allowed")
    await add(kim, "answers", "kim")
    expect(await valuesFor(reader, "answers")).toEqual([])
    expect(await refusal(add({ ...ada, scopes: ["read"] }, "tasks"))).toBe("not_allowed")
  })

  it("count a person and their agents as one", async () => {
    await add(agentOf(kim), "votes")
    expect(await refusal(add(kim, "votes"))).toBe("conflict")
    expect(await refusal(add(ada, "votes"))).toBe(fine)
  })

  it("have limits", async () => {
    parts = newHost({ limits: { fileBytes: 100, versionBytes: 100, files: 1, manifestBytes: 1000, recordBytes: 10, records: 2 } })
    artifacts = createArtifacts(parts.host)
    artifactId = (await artifacts.publish(ada, { space: "team", ...page, data })).artifact.id
    expect(await refusal(add(ada, "tasks", "\u00e9".repeat(5)))).toBe("too_large")
    const { id } = await add(ada, "tasks", "\u00e9".repeat(4))
    expect(await refusal(artifacts.changeRecord(ada, at("tasks"), { id, rev: 1, value: "a".repeat(9) }))).toBe("too_large")
    await add(ada, "news")
    expect(await refusal(add(ada, "tasks"))).toBe("too_large")
  })

  it("can be any JSON, and nothing else", async () => {
    const nested = (levels: number) => JSON.parse("[".repeat(levels) + "]".repeat(levels)) as unknown
    for (const value of [undefined, () => 1, nested(102)]) expect(await refusal(artifacts.addRecord(ada, at("tasks"), { value }))).toBe("invalid")
    for (const value of [null, 0, "", nested(100)]) expect((await add(ada, "tasks", value)).value).toEqual(value)
    expect((await add(ada, "tasks", { on: new Date(0), no: undefined })).value).toEqual({ on: "1970-01-01T00:00:00.000Z" })
  })

  it("don't repeat for an agent what its person sent with the same key", async () => {
    const input = { value: "secret", key: "1" }
    const first = await artifacts.addRecord(kim, at("answers"), input)
    expect(await artifacts.addRecord(kim, at("answers"), input)).toEqual({ ...first, result: "repeated" })
    expect(await refusal(artifacts.addRecord(kim, at("answers"), { value: "b", key: "1" }))).toBe("invalid")
    expect(await refusal(artifacts.addRecord(agentOf(kim), at("answers"), input))).toBe("invalid")
  })
})

describe("changes", () => {
  it("only have what the caller may see", async () => {
    const { after = "" } = await artifacts.listRecords(ada, at("answers"))
    const theirs = await add(ada, "answers", "ada")
    const mine = await add(kim, "answers", "kim")
    const first = await artifacts.recordChanges(kim, at("answers"), { after })
    expect(first.changed).toEqual([mine])
    await artifacts.removeRecord(ada, at("answers"), theirs.id)
    expect(await artifacts.recordChanges(kim, at("answers"), { after: first.after })).toMatchObject({ changed: [], removed: [] })
    expect((await artifacts.recordChanges(ada, at("answers"), { after: first.after })).removed).toEqual([theirs.id])
  })

  it("fill pages with what is visible", async () => {
    for (let index = 0; index < 5; index++) await add(index === 4 ? kim : ada, "answers", index)
    const first = await artifacts.listRecords(kim, at("answers"), { limit: 1 })
    expect([first.items.map(({ value }) => value), first.after]).toEqual([[4], "5"])
    const [one] = (await artifacts.listRecords(ada, at("answers"), { limit: 1 })).items
    expect(one?.value).toBe(0)
  })

  it("are forgotten after 30 days", async () => {
    const { after = "" } = await artifacts.listRecords(ada, at("tasks"))
    await artifacts.removeRecord(ada, at("tasks"), (await add(ada, "tasks")).id)
    const cleanAfter = async (days: number) => {
      parts.clock.now = new Date(parts.clock.now.getTime() + days * DAY)
      await artifacts.cleanUp()
      return refusal(artifacts.recordChanges(ada, at("tasks"), { after }))
    }
    expect([await cleanAfter(29), await cleanAfter(2)]).toEqual([fine, "gone"])
  })
})

describe("waiting for changes", () => {
  it("asks the database once a second, however many wait", async () => {
    const { store } = parts.host
    const all = Array.from({ length: 100 }, () => waitFor(kim, { waitSeconds: 30 }))
    await vi.advanceTimersByTimeAsync(0)
    const looks = vi.spyOn(store, "recordPosition")
    const lists = vi.spyOn(store, "listRecordChanges")
    const opens = vi.spyOn(store, "getArtifact")
    await vi.advanceTimersByTimeAsync(10_000)
    expect([looks.mock.calls.length, lists.mock.calls.length, opens.mock.calls.length]).toEqual([10, 0, 0])
    await add(ada, "tasks", "new")
    await vi.advanceTimersByTimeAsync(1000)
    expect(all.every(({ answer }) => JSON.stringify(answer.news) === `["new"]`)).toBe(true)
    looks.mockClear()
    await vi.advanceTimersByTimeAsync(5000)
    expect(looks).not.toHaveBeenCalled()
  })

  it("notices when the database fails", async () => {
    const { answer } = waitFor(kim, { waitSeconds: 30 })
    await vi.advanceTimersByTimeAsync(0)
    const fails = new ArtifactError("rate_limited", "Too much at once")
    vi.spyOn(parts.host.store, "recordPosition").mockRejectedValue(fails)
    vi.spyOn(parts.host.store, "listRecordChanges").mockRejectedValue(fails)
    await vi.advanceTimersByTimeAsync(1000)
    expect(answer.news).toBe("rate_limited")
  })

  let after: string
  beforeEach(async () => {
    after = (await artifacts.listRecords(ada, at("tasks"))).after ?? ""
    vi.useFakeTimers()
  })
  const waitFor = (who: Caller, options: { waitSeconds: number; signal?: AbortSignal }, collection = "tasks") => {
    const answer = { news: undefined as unknown }
    const done = artifacts.recordChanges(who, at(collection), { after, ...options }).then(
      (news) => { answer.news = news.changed.map(({ value }) => value) },
      (error: { code: string }) => { answer.news = error.code },
    )
    return { answer, done }
  }

  it("ends as soon as there is something to see", async () => {
    const { answer } = waitFor(kim, { waitSeconds: 30 })
    const hidden = waitFor(kim, { waitSeconds: 30 }, "answers").answer
    await vi.advanceTimersByTimeAsync(5000)
    await add(ada, "answers", "hidden")
    await vi.advanceTimersByTimeAsync(1000)
    expect([answer.news, hidden.news]).toEqual([undefined, undefined])
    await add(ada, "tasks", "new")
    await vi.advanceTimersByTimeAsync(1000)
    expect([answer.news, hidden.news]).toEqual([["new"], undefined])
    await vi.advanceTimersByTimeAsync(23_000)
    expect(hidden.news).toEqual([])
  })

  it("ends after 50 seconds, or when nobody waits anymore", async () => {
    const stop = new AbortController()
    const [long, stopped] = [waitFor(ada, { waitSeconds: 1e6 }), waitFor(ada, { waitSeconds: 30, signal: stop.signal })]
    stop.abort()
    await stopped.done
    await vi.advanceTimersByTimeAsync(49_000)
    expect([long.answer.news, stopped.answer.news]).toEqual([undefined, []])
    await vi.advanceTimersByTimeAsync(1000)
    expect(long.answer.news).toEqual([])
    expect(vi.getTimerCount()).toBe(0)
  })

  it("ends earlier if the host says so, but never so soon that others ask all the time", async () => {
    parts.host.longestWaitSeconds = 20
    const short = waitFor(ada, { waitSeconds: 30 }).answer
    parts.host.longestWaitSeconds = 0
    const shortest = waitFor(ada, { waitSeconds: 30 }).answer
    await vi.advanceTimersByTimeAsync(900)
    expect(shortest.news).toBeUndefined()
    await vi.advanceTimersByTimeAsync(100)
    expect(shortest.news).toEqual([])
    await vi.advanceTimersByTimeAsync(18_000)
    expect(short.news).toBeUndefined()
    await vi.advanceTimersByTimeAsync(1000)
    expect(short.news).toEqual([])
  })

  it("ends when the access is taken away", async () => {
    const { answer } = waitFor(kim, { waitSeconds: 30 })
    await vi.advanceTimersByTimeAsync(2000)
    parts.host.store.share(artifactId, kim.person.id, [])
    await add(ada, "tasks", "secret")
    await vi.advanceTimersByTimeAsync(1000)
    expect(answer.news).toBe("not_found")
  })

  it("uses the store's own signal, and goes on if it fails", async () => {
    const waiting: (() => void)[] = []
    const looks = vi.spyOn(parts.host.store, "listRecordChanges")
    Object.assign(parts.host.store, { whenRecordsChange: () => new Promise<void>((resolve) => waiting.push(resolve)) })
    const { answer } = waitFor(ada, { waitSeconds: 30 })
    await vi.advanceTimersByTimeAsync(10_000)
    expect(looks).toHaveBeenCalledTimes(1)
    await add(ada, "tasks", "new")
    for (const tell of waiting) tell()
    await vi.advanceTimersByTimeAsync(0)
    expect(answer.news).toEqual(["new"])

    after = (await artifacts.listRecords(ada, at("tasks"))).after ?? ""
    Object.assign(parts.host.store, { whenRecordsChange: () => Promise.reject(new Error("lost")) })
    const other = waitFor(ada, { waitSeconds: 30 }).answer
    await vi.advanceTimersByTimeAsync(5000)
    expect(looks.mock.calls.length).toBeLessThan(10)
    await add(ada, "tasks", "newer")
    await vi.advanceTimersByTimeAsync(1000)
    expect(other.news).toEqual(["newer"])
  })
})
