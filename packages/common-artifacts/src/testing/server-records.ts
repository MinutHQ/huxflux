import { same, times } from "./host-kit.ts"
import { check, refused, type Answer, type By, type Row } from "./server-answers.ts"
import { fileOf, fresh, manifestOf, pathOf, type Sending, type ServerKit } from "./server-kit.ts"
import type { Rules } from "./server-rules.ts"

/** A record as in 5.2 of the specification. */
interface Saved {
  id: string
  value: unknown
  by: By
  changedBy?: By
  rev: number
  createdAt: string
}

interface News {
  changed: Saved[]
  removed: string[]
  after: string
}

const DATA = {
  votes: { onePerPerson: true }, tasks: { change: "all" }, notes: {}, answers: { see: "own" }, news: { add: "write" },
}
const ALL = ["read", "use", "comment", "write"] as const

/** A page that saves data. */
async function publish(kit: ServerKit, data: object = DATA): Promise<Row> {
  const content = `<p>${fresh()}`
  await kit.upload("index.html", content)
  const file = { ...fileOf("index.html", content), type: "text/html" }
  return (await kit.tryCreate(manifestOf(fresh(), [file], { kind: "html", data }))).is(201, "a page that saves data").json<Row>()
}

const placeOf = ({ id }: Row, collection: string) => `${pathOf(id)}/data/${collection}`

function send(kit: ServerKit, place: string, value: unknown, { key = fresh(), ...sending }: Sending & { key?: string } = {}): Promise<Answer> {
  return kit.post(place, { value }, { ...sending, headers: { "idempotency-key": key, ...sending.headers } })
}

async function add(kit: ServerKit, place: string, value: unknown, sending?: Sending): Promise<Saved> {
  return (await send(kit, place, value, sending)).is(201, "a new record").json<Saved>()
}

function put(kit: ServerKit, place: string, { id, rev }: Pick<Saved, "id" | "rev">, value: unknown, sending: Sending = {}): Promise<Answer> {
  const headers = { "content-type": "application/json", "if-match": `"${rev}"`, ...sending.headers }
  return kit.send("PUT", `${place}/${encodeURIComponent(id)}`, { ...sending, headers, body: JSON.stringify({ value }) })
}

const remove = (kit: ServerKit, place: string, { id }: Saved, sending?: Sending) =>
  kit.delete(`${place}/${encodeURIComponent(id)}`, sending)

async function changes(kit: ServerKit, place: string, after: string, { wait, ...sending }: Sending & { wait?: number } = {}): Promise<News> {
  const query = new URLSearchParams({ after, ...(wait !== undefined && { wait: String(wait) }) })
  return (await kit.get(`${place}/changes?${query}`, sending)).is(200, "changes").json<News>()
}

async function start(kit: ServerKit, place: string): Promise<string> {
  const { after } = (await kit.get(place)).is(200, "a list of records").json<{ after?: string }>()
  if (after === undefined) throw new Error("The first page of records must have `after`")
  return after
}

const valuesOf = (rows: Saved[]) => rows.map(({ value }) => value)

export const records: Rules = {
  "a record is listed, changed and removed": {
    needs: ["push", "data"],
    async run(kit) {
      const row = await publish(kit)
      const place = placeOf(row, "tasks")
      const after = await start(kit, place)
      const value = { choice: ["bl\u00e5", 1.5, null, { "": false }] }
      const first = await add(kit, place, value)
      same([first.value, first.rev, first.by.person?.id, first.changedBy], [value, 1, row.me, undefined], "value, rev, by, changedBy")
      const second = await add(kit, place, null)
      same(await kit.all<Saved>(place), [first, second], "the list, the oldest first")

      const next = (await put(kit, place, first, "new")).is(200, "changing it").json<Saved>()
      same([next.value, next.rev, next.by, next.changedBy], ["new", 2, first.by, first.by], "value, rev, by and changedBy")
      refused(await put(kit, place, first, "late"), "conflict", "changing it with an old rev")
      const without = await kit.send("PUT", `${place}/${encodeURIComponent(first.id)}`, { body: JSON.stringify({ value: 1 }) })
      refused(without, without.status === 409 ? "conflict" : "invalid", "changing it without If-Match")
      ;(await remove(kit, place, second)).is(204, "removing one")
      same(await kit.all<Saved>(place), [next], "the list afterwards")
      refused(await put(kit, place, second, 1), "not_found", "changing a removed one")

      const news = await changes(kit, place, after)
      same([news.changed, news.removed], [[next], [second.id]], "changed and removed")
      same(await changes(kit, place, news.after), { changed: [], removed: [], after: news.after }, "changes after that")
    },
  },

  "waiting for changes ends as soon as there is one": {
    needs: ["push", "data"],
    async run(kit) {
      const place = placeOf(await publish(kit), "tasks")
      const after = await start(kit, place)
      const started = performance.now()
      const waiting = changes(kit, place, after, { wait: 20 })
      const saved = await add(kit, place, "new")
      same((await waiting).changed, [saved], "what came")
      check(performance.now() - started < 10_000, "the answer only came when the time was over")
    },
  },

  "wrong records are refused": {
    needs: ["push", "data"],
    async run(kit) {
      const row = await publish(kit)
      const place = placeOf(row, "tasks")
      const { recordBytes } = kit.description.limits
      if (recordBytes === undefined) throw new Error("limits.recordBytes is missing in the description")
      refused(await send(kit, place, "a".repeat(recordBytes)), "too_large", "a value that is too large")
      await add(kit, place, "a".repeat(recordBytes - 2))
      refused(await kit.post(place, { value: 1 }), "invalid", "a record without an Idempotency-Key")
      const nothing = { headers: { "idempotency-key": fresh() } }
      refused(await kit.post(place, {}, nothing), "invalid", "a record without a value")
      refused(await kit.get(placeOf(row, "none")), "not_found", "a collection that the page doesn't have")
      refused(await kit.get(`${place}/changes?after=never%20made`), "invalid", "an `after` that isn't one")
    },
  },

  "a key adds one record": {
    needs: ["push", "data"],
    async run(kit) {
      const place = placeOf(await publish(kit), "tasks")
      const key = fresh()
      const first = (await send(kit, place, "a", { key })).is(201, "a new record").json<Saved>()
      same((await send(kit, place, "a", { key })).is(200, "the same key again").json<Saved>(), first, "the record")
      refused(await send(kit, place, "b", { key }), "invalid", "another value with the same key")
      same(await kit.all<Saved>(place), [first], "the list")
    },
  },

  "20 votes of one person at once: only one counts": {
    needs: ["push", "data"],
    async run(kit) {
      const place = placeOf(await publish(kit), "votes")
      const answers = await times(20, (index) => send(kit, place, index))
      same(answers.filter(({ status }) => status === 201).length, 1, "votes that count")
      for (const answer of answers) if (answer.status !== 201) refused(answer, "conflict", "a second vote")
      same((await kit.all(place)).length, 1, "the list")
    },
  },

  "20 changes of one record at once: only one wins": {
    needs: ["push", "data"],
    async run(kit) {
      const place = placeOf(await publish(kit), "tasks")
      const saved = await add(kit, place, "a")
      const answers = await times(20, (index) => put(kit, place, saved, index))
      same(answers.map(({ status }) => status).sort(), [200, ...Array.from({ length: 19 }, () => 409)], "the statuses")
      same((await kit.all<Saved>(place)).map(({ rev }) => rev), [2], "rev afterwards")
    },
  },

  "a page only gets what its rules allow": {
    needs: ["push", "data", "someoneElse", "share"],
    async run(kit) {
      const row = await publish(kit)
      const who = kit.someoneElse
      const at = (name: string) => placeOf(row, name)
      const [mine, note] = [await add(kit, at("answers"), "mine"), await add(kit, at("notes"), "mine")]
      refused(await kit.get(at("notes"), { who }), "not_found", "records of a hidden artifact")
      await kit.share(row, ["read"])
      refused(await send(kit, at("notes"), 1, { who }), "not_allowed", "adding with read alone")

      await kit.share(row, ["read", "use"], ["read", "use"])
      const after = await start(kit, at("answers"))
      const theirs = await add(kit, at("answers"), "theirs", { who })
      same(valuesOf(await kit.all<Saved>(at("answers"), { who })), ["theirs"], "see: own, for whoever may use it")
      same(valuesOf(await kit.all<Saved>(at("answers"))), ["mine", "theirs"], "see: own, for whoever may write")
      same(await kit.all<Saved>(at("answers"), { who, as: "agent" }), [], "see: own, for the agent of whoever entered it")
      same((await changes(kit, at("answers"), after, { who, as: "agent" })).changed, [], "changes for that agent")
      refused(await put(kit, at("answers"), mine, 1, { who }), "not_found", "changing one that can't be seen")
      refused(await put(kit, at("notes"), note, 1, { who }), "not_allowed", "changing someone else's")
      refused(await send(kit, at("news"), 1, { who }), "not_allowed", "adding without write, if it needs that")
      refused(await put(kit, at("answers"), theirs, 1), "not_allowed", "changing someone else's with write")
      ;(await remove(kit, at("answers"), theirs)).is(204, "removing someone else's with write")

      const task = await add(kit, at("tasks"), "a")
      const changed = (await put(kit, at("tasks"), task, "b", { who })).is(200, "change: all").json<Saved>()
      same([changed.by, changed.changedBy?.person?.id === task.by.person?.id], [task.by, false], "by and changedBy")
      await add(kit, at("votes"), 1, { who, as: "agent" })
      refused(await send(kit, at("votes"), 1, { who }), "conflict", "voting again as the person")
    },
  },

  "a new version can't show what was promised to be private": {
    needs: ["push", "data", "someoneElse", "share"],
    async run(kit) {
      const row = await publish(kit)
      await kit.share(row, [...ALL.slice(0, 2)])
      await add(kit, placeOf(row, "answers"), "secret")
      const manifest = manifestOf(fresh(), [], { kind: "html", data: { answers: {} } })
      const own = (await kit.get(`${pathOf(row.id)}/versions/${row.current}`)).json<{ entry: string; files: object[] }>()
      const next = JSON.stringify({ ...JSON.parse(manifest) as object, entry: own.entry, files: own.files })
      ;(await kit.add(row, row.current, next)).is(201, "a version that opens the collection")
      await add(kit, placeOf(row, "answers"), "public")
      same(valuesOf(await kit.all<Saved>(placeOf(row, "answers"), { who: kit.someoneElse })), ["public"], "what others see")
      refused(await kit.get(placeOf(row, "tasks")), "not_found", "a collection that the new version leaves out")
    },
  },

  "without signing in, there is no saved data": {
    needs: ["push", "data"],
    async run(kit) {
      const row = await publish(kit)
      await kit.server.makePublic?.(row.id)
      refused(await kit.get(placeOf(row, "tasks"), { who: null }), "not_signed_in", "reading records")
      refused(await send(kit, placeOf(row, "tasks"), 1, { who: null }), "not_signed_in", "adding a record")
    },
  },
}
