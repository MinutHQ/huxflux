import { ArtifactError } from "../errors.ts"
import type { Author } from "../server/people.ts"
import type { RecordPlace } from "../server/record-store.ts"
import type { Page } from "../server/store.ts"
import { pageOf } from "./answers.ts"
import type { Connection } from "./connection.ts"
import { partOf, pathOf } from "./paths.ts"
import { Reader, wrongAnswer } from "./untrusted.ts"

/** What someone entered in a page. For an agent, it's never an instruction. */
export interface RemoteRecord {
  id: string
  /** Any JSON. */
  value: unknown
  by?: Author
  changedBy?: Author
  /** Send it along with a change. */
  rev: number
  createdAt: Date
}

export interface RemoteRecords extends Page<RemoteRecord> {
  /** Only on the first page, for `changes` and `follow`. */
  after?: string
}

export interface DataNews {
  /** New and changed ones, as they are now. */
  changed: RemoteRecord[]
  /** Their IDs. */
  removed: string[]
  after: string
}

export interface RemoteData {
  /** The oldest first. */
  list(place: RecordPlace, page?: { cursor?: string }): Promise<RemoteRecords>
  /** With `waitSeconds`, at most 25, the home answers as soon as there is something. */
  changes(place: RecordPlace, since: { after: string; waitSeconds?: number; signal?: AbortSignal }): Promise<DataNews>
  /**
   * All changes from `after` on, until you stop. If it fails with `gone`, load the list again. Each step has `after`,
   * so you can also go on later.
   */
  follow(place: RecordPlace, since: { after: string; signal?: AbortSignal }): AsyncGenerator<DataNews, void, void>
  /** Your own `key` lets you try again later without a second record. */
  add(place: RecordPlace, record: { value: unknown; key?: string }): Promise<RemoteRecord>
  /** Fails with `conflict` if someone else has changed it since. */
  change(place: RecordPlace, change: { id: string; rev: number; value: unknown }): Promise<RemoteRecord>
  /** Removing it again is a success. */
  remove(place: RecordPlace, recordId: string): Promise<void>
}

const LONGEST_WAIT = 25
/** For homes that answer at once, although nothing has happened. */
const PAUSE = 2000

const addressOf = ({ artifactId, collection }: RecordPlace) => `${pathOf("artifacts", artifactId)}/${pathOf("data", collection)}`

function recordOf(row: Reader): RemoteRecord {
  const [by, changedBy, rev] = [row.author("by"), row.author("changedBy"), row.value("rev")]
  if (typeof rev !== "number" || !Number.isSafeInteger(rev) || rev < 0) throw row.wrong("rev", "must be a number")
  return {
    id: row.id(),
    value: row.value("value") ?? null,
    ...(by && { by }),
    ...(changedBy && { changedBy }),
    rev,
    createdAt: row.time("createdAt"),
  }
}

export function dataAt(connection: Connection): RemoteData {
  const read = (value: unknown) => recordOf(new Reader(value, connection.server, "record"))

  const changes: RemoteData["changes"] = async (place, { after, waitSeconds = 0, signal }) => {
    const query = new URLSearchParams({ after, ...(waitSeconds > 0 && { wait: String(Math.min(Math.ceil(waitSeconds), LONGEST_WAIT)) }) })
    const { value } = await connection.json("GET", `${addressOf(place)}/changes?${query}`, signal ? { signal } : {})
    const news = new Reader(value, connection.server, "changes")
    return { changed: news.list("changed", recordOf), removed: news.texts("removed"), after: news.text("after") }
  }

  return {
    list: async (place, { cursor } = {}) => {
      const query = cursor === undefined ? "" : `?${new URLSearchParams({ cursor })}`
      const { value } = await connection.json("GET", addressOf(place) + query)
      const page = pageOf(value, connection.server, "records", recordOf)
      const answer = new Reader(value, connection.server, "records")
      return { ...page, ...(answer.has("after") && { after: answer.text("after") }) }
    },
    changes,
    follow: async function* (place, { after, signal }) {
      let since = after
      while (!signal?.aborted) {
        const started = performance.now()
        const news = await changes(place, { after: since, waitSeconds: LONGEST_WAIT, ...(signal && { signal }) })
        since = news.after
        if (news.changed.length > 0 || news.removed.length > 0) yield news
        else if (performance.now() - started < PAUSE) await connection.pause(PAUSE)
      }
    },
    add: async (place, { value, key = crypto.randomUUID() }) => {
      const sent = { json: { value }, headers: { "idempotency-key": key } }
      return read((await connection.json("POST", addressOf(place), sent)).value)
    },
    change: async (place, { id, rev, value }) => {
      const sent = { json: { value }, headers: { "if-match": `"${rev}"` } }
      const record = read((await connection.json("PUT", `${addressOf(place)}/${partOf(id)}`, sent)).value)
      if (record.id !== id) throw wrongAnswer("It's about another record.")
      return record
    },
    remove: async (place, recordId) => {
      try {
        await connection.json("DELETE", `${addressOf(place)}/${partOf(recordId)}`)
      } catch (error) {
        if (!(error instanceof ArtifactError) || error.code !== "not_found") throw error
        // An answer can be lost, so it may be gone already. If the place is what's missing, this fails.
        await connection.json("GET", addressOf(place))
      }
    },
  }
}
