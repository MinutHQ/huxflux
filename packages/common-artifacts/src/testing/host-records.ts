import type { AddRecordResult, RecordNews, RecordPlace, RecordRow, RecordStore } from "../server/record-store.ts"
import type { Caller } from "../server/people.ts"
import { authorOf } from "../server/rights.ts"
import { after, count, same, START, times, type Kit } from "./host-kit.ts"

type Rule = <Context>(kit: Kit<Context>) => Promise<void>

function storeOf<Context>({ host }: Kit<Context>): RecordStore<Context> {
  if (host.data) return host.data
  throw new Error("`open` must return `data` too")
}

interface Adding<Context> {
  who?: Caller<Context>
  key?: string
  most?: number
  onePerPerson?: boolean
}

const votesOf = (artifactId: string): RecordPlace => ({ artifactId, collection: "votes" })

function add<Context>(kit: Kit<Context>, place: RecordPlace, value: unknown, options: Adding<Context> = {}): Promise<AddRecordResult> {
  const { who = kit.ada, key = kit.key(), most = 1000, onePerPerson = false } = options
  const record = { value, by: authorOf(who), rev: 1, createdAt: START, isPrivate: false }
  const idempotency = { key, request: kit.id(JSON.stringify(value)) }
  return storeOf(kit).addRecord(who, { ...place, record, onePerPerson, most, idempotency })
}

function recordIn(added: AddRecordResult): RecordRow {
  if ("record" in added) return added.record
  throw new Error(`addRecord: expected a record, got ${added.result}`)
}

function change<Context>(kit: Kit<Context>, place: RecordPlace, { id, rev }: RecordRow, value: unknown) {
  const changes = { value, isPrivate: true, changedBy: authorOf(kit.kim) }
  return storeOf(kit).changeRecord(kit.kim, { ...place, recordId: id, rev, changes })
}

const remove = <Context>(kit: Kit<Context>, place: RecordPlace, { id }: RecordRow) =>
  storeOf(kit).removeRecord(kit.ada, { ...place, recordId: id, at: START })

const namesOf = (news: RecordNews | null) =>
  news?.changes.map(({ record, isRemoved }) => (isRemoved ? `- ${record.id}` : record.id)) ?? "forgotten"

const codeOf = (error: unknown) =>
  typeof error === "object" && error !== null && "code" in error ? error.code : String(error)

export const records: Record<string, Rule> = {
  "a record comes back as it was saved": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const values = [{ b: [1, "\u{1f33b}' OR 1=1", null], a: { "": 1.5 } }, "a\u0000b\ud800", null, false, 0, []]
    for (const value of values) {
      const row = recordIn(await add(kit, place, value, { who: kit.agentOf(kit.ada) }))
      const saved = { id: row.id, value, by: authorOf(kit.agentOf(kit.ada)), rev: 1, createdAt: START, isPrivate: false }
      same(row, saved, "what addRecord returns")
      same(await storeOf(kit).getRecord(place, row.id), saved, "getRecord")
    }
    const { items } = await storeOf(kit).listRecords(place, { limit: 9 })
    same(items.map(({ value }) => value), values, "listRecords, the oldest first")
  },

  "a change needs the newest rev": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const row = recordIn(await add(kit, place, "a"))
    const next = { ...row, value: "b", rev: 2, isPrivate: true, changedBy: authorOf(kit.kim) }
    same(await change(kit, place, row, "b"), { result: "changed", record: next }, "the first change")
    same(await change(kit, place, row, "c"), { result: "conflict" }, "another one with the same rev")
    same(await storeOf(kit).getRecord(place, row.id), next, "the record afterwards")
    await remove(kit, place, row)
    same(await change(kit, place, next, "c"), { result: "not_found" }, "once it's removed")
  },

  "a record belongs to one collection of one artifact": async (kit) => {
    const [mine, other] = [votesOf((await kit.create("v1")).id), votesOf((await kit.create("v1")).id)]
    const row = recordIn(await add(kit, mine, "a"))
    for (const wrong of [other, { ...mine, collection: "tasks" }]) {
      same(await storeOf(kit).getRecord(wrong, row.id), null, "getRecord elsewhere")
      same((await change(kit, wrong, row, "b")).result, "not_found", "changeRecord elsewhere")
      await remove(kit, wrong, row)
      same((await storeOf(kit).listRecords(wrong, { limit: 9 })).items, [], "listRecords elsewhere")
      same(namesOf(await storeOf(kit).listRecordChanges(wrong, { after: await start(kit), limit: 9 })), [], "changes elsewhere")
    }
    same(await storeOf(kit).getRecord(mine, row.id), row, "the record afterwards")
    for (const id of ["", "' OR 1=1", "9".repeat(500)]) same(await storeOf(kit).getRecord(mine, id), null, `the record "${id}"`)
  },

  "a list of records has pages, the oldest first": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const rows: RecordRow[] = []
    for (const value of ["a", "b", "c", "d"]) rows.push(recordIn(await add(kit, place, value)))
    const [first, second] = rows
    if (!first || !second) throw new Error("There must be records")
    await change(kit, place, first, "changed")
    await remove(kit, place, second)
    const page = await storeOf(kit).listRecords(place, { limit: 2 })
    same(page.items.map(({ value }) => value), ["changed", "c"], "the first page")
    if (page.next === undefined) throw new Error("There must be a second page")
    const last = await storeOf(kit).listRecords(place, { limit: 2, cursor: page.next })
    same([last.items.map(({ value }) => value), last.next], [["d"], undefined], "the second page")
  },

  "an addition is checked in order: key, one per person, the most": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const key = kit.key()
    const strict = { most: 1, onePerPerson: true }
    const first = recordIn(await add(kit, place, "a", { key }))
    same(await add(kit, place, "a", { key, ...strict }), { result: "repeated", record: first }, "the same key again")
    same((await add(kit, place, "b", { key, ...strict })).result, "key_reused", "the same key for something else")
    same((await add(kit, place, "a", { who: kit.agentOf(kit.ada), ...strict })).result, "has_one", "a second one through an agent")
    same((await add(kit, place, "a", { key, who: kit.kim, ...strict })).result, "too_many", "one of someone else")
    same((await add(kit, { ...place, collection: "tasks" }, "a", strict)).result, "too_many", "in another collection")
    same((await add(kit, place, "a", { key, who: kit.kim, onePerPerson: true })).result, "created", "the same key of someone else")
    await remove(kit, place, first)
    same((await add(kit, place, "b", { key, most: 2, onePerPerson: true })).result, "created", "after the first one is removed")
  },

  "changes come in order, each record once": async (kit) => {
    const store = storeOf(kit)
    const place = votesOf((await kit.create("v1")).id)
    const since = await store.recordPosition(place.artifactId)
    const [a, b, c] = [recordIn(await add(kit, place, "a")), recordIn(await add(kit, place, "b")), recordIn(await add(kit, place, "c"))]
    await change(kit, place, a, "a2")
    await remove(kit, place, b)
    const news = await store.listRecordChanges(place, { after: since, limit: 9 })
    same([namesOf(news), news?.hasMore], [[c.id, a.id, `- ${b.id}`], false], "all changes")
    same(news?.changes[1]?.record.value, "a2", "a changed record as it is now")
    same(news?.changes[2]?.record.by, b.by, "who had added the removed one")
    same(news?.after, await store.recordPosition(place.artifactId), "after")
    const first = await store.listRecordChanges(place, { after: since, limit: 2 })
    same([namesOf(first), first?.hasMore], [[c.id, a.id], true], "with a limit")
    const rest = await store.listRecordChanges(place, { after: first?.after ?? "", limit: 2 })
    same([namesOf(rest), rest?.hasMore, rest?.after], [[`- ${b.id}`], false, news?.after], "the rest")
    same(namesOf(await store.listRecordChanges(place, { after: news?.after ?? "", limit: 2 })), [], "nothing new")
    const wrong = await store.listRecordChanges(place, { after: "?", limit: 2 }).then(() => "none", codeOf)
    same(wrong, "invalid", "an `after` that isn't one")
  },

  "removals are forgotten later, and then nobody misses them unnoticed": async (kit) => {
    const store = storeOf(kit)
    const place = votesOf((await kit.create("v1")).id)
    const before = await store.recordPosition(place.artifactId)
    const row = recordIn(await add(kit, place, "a"))
    await remove(kit, place, row)
    const later = await store.recordPosition(place.artifactId)
    await store.forgetRemovedRecords(START)
    same(namesOf(await store.listRecordChanges(place, { after: before, limit: 9 })), [`- ${row.id}`], "too early")
    await store.forgetRemovedRecords(after(1))
    same(namesOf(await store.listRecordChanges(place, { after: before, limit: 9 })), "forgotten", "from before the removal")
    same(namesOf(await store.listRecordChanges(place, { after: later, limit: 9 })), [], "from after it")
  },

  "records are deleted together with their artifact": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const row = recordIn(await add(kit, place, "a"))
    await kit.deleteArtifact(place.artifactId)
    same(await storeOf(kit).getRecord(place, row.id), null, "getRecord")
    same((await storeOf(kit).listRecords(place, { limit: 9 })).items, [], "listRecords")
    same((await add(kit, place, "b")).result, "not_found", "addRecord")
    await remove(kit, place, row)
  },
}

/** The position of an artifact that has nothing yet. */
async function start<Context>(kit: Kit<Context>): Promise<string> {
  return storeOf(kit).recordPosition((await kit.create("empty")).id)
}

const MANY = 20

export const recordRaces: Record<string, Rule> = {
  "20 votes of one person at once: only one counts": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const results = await times(MANY, (index) => add(kit, place, index, { onePerPerson: true }))
    same(count(results), { created: 1, has_one: MANY - 1 }, "what they hear")
  },

  "20 records with one key at once: only one is kept": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const key = kit.key()
    same(count(await times(MANY, () => add(kit, place, "a", { key }))), { created: 1, repeated: MANY - 1 }, "what they hear")
  },

  "20 changes of one record at once: only one wins": async (kit) => {
    const place = votesOf((await kit.create("v1")).id)
    const row = recordIn(await add(kit, place, "a"))
    same(count(await times(MANY, (index) => change(kit, place, row, index))), { changed: 1, conflict: MANY - 1 }, "what they hear")
  },

  "20 records at once: never more than the most, and whoever follows misses none": async (kit) => {
    const store = storeOf(kit)
    const place = votesOf((await kit.create("v1")).id)
    let since = await store.recordPosition(place.artifactId)
    const heard = new Set<string>()
    const listen = async () => {
      const news = await store.listRecordChanges(place, { after: since, limit: 100 })
      for (const { record } of news?.changes ?? []) heard.add(record.id)
      since = news?.after ?? since
    }
    let isDone = false
    const following = (async () => { while (!isDone) await listen() })()
    const results = await times(MANY, (index) => add(kit, place, index, { most: 15 }))
    isDone = true
    await following
    await listen()
    same(count(results), { created: 15, too_many: MANY - 15 }, "what they hear")
    same(heard.size, 15, "records that the changes have")
  },
}
