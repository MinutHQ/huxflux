import { ArtifactError } from "../errors.ts"
import type { Collection } from "../format/manifest.ts"
import type { Action, Author } from "../server/people.ts"

interface Place {
  artifactId: string
  collection: string
}

export interface PageRecord {
  id: string
  value: unknown
  by?: Author
  changedBy?: Author
  rev: number
  createdAt: Date | string
}

/**
 * Gets and saves records. `client.data` fits as it is. If your web page can't reach the home, pass this on through your
 * server. Throw an `ArtifactError` for what the home refuses. For the page, any other error means `unavailable`.
 */
export interface PageData {
  list(place: Place, page: { cursor?: string }): Promise<{ items: PageRecord[]; next?: string; after?: string }>
  changes(
    place: Place,
    since: { after: string; waitSeconds: number; signal: AbortSignal },
  ): Promise<{ changed: PageRecord[]; removed: string[]; after: string }>
  add(place: Place, record: { value: unknown; key: string }): Promise<PageRecord>
  change(place: Place, change: { id: string; rev: number; value: unknown }): Promise<PageRecord>
  remove(place: Place, recordId: string): Promise<void>
}

export interface PageOptions {
  artifactId: string
  /** `data` in the manifest of the version that is shown. The page reaches nothing else. */
  collections: Record<string, Collection>
  data: PageData
  /** What the person may do. */
  can: Action[]
  /** The person, with the ID that they have in this artifact. */
  me: { id: string; name: string }
  /** They have agreed earlier that this artifact can save something in their name. */
  hasAgreed?: boolean
  /**
   * Asks the person, before the page saves something for the first time. Say that others will see their name and what
   * the page saves. Without a yes, nothing is saved. It's called at most once.
   */
  ask: () => Promise<boolean>
}

export type Message = Record<string, unknown>

const MOST_AT_ONCE = 50
const WAIT_SECONDS = 25
const PAUSE = 2000
const LONGEST_PAUSE = 60_000
/** Asking again wouldn't help. */
const FINAL = new Set(["not_found", "not_allowed", "not_signed_in"])

const isObject = (value: unknown): value is Message => typeof value === "object" && value !== null

function textIn(params: Message, name: string): string {
  const value = params[name]
  if (typeof value === "string") return value
  throw new ArtifactError("invalid", `${name}: must be a text`)
}

function valueIn({ value }: Message): unknown {
  try {
    // A message can have more than JSON can say.
    return JSON.parse(JSON.stringify(value)) as unknown
  } catch {
    throw new ArtifactError("invalid", "value: must be JSON")
  }
}

/** Without pictures, because they would tell their server who is looking. */
function plain({ id, value, by, changedBy, rev, createdAt }: PageRecord): Message {
  const author = ({ person, agent }: Author) => ({
    ...(person && { person: { id: person.id, name: person.name } }),
    ...(agent && { agent: { ...(agent.id !== undefined && { id: agent.id }), name: agent.name, ...(agent.system !== undefined && { system: agent.system }) } }),
  })
  const at = typeof createdAt === "string" ? createdAt : createdAt.toISOString()
  return { id, value, ...(by && { by: author(by) }), ...(changedBy && { changedBy: author(changedBy) }), rev, createdAt: at }
}

function failure(error: unknown): Message {
  const [code, message] = error instanceof ArtifactError ? [error.code, error.message] : ["unavailable", "The home can't be reached."]
  return { code: -32000, message, data: { code } }
}

const declined = { code: -32000, message: "The person doesn't want this page to save something.", data: { code: "declined" } }

/** Answers what one page asks, as in 5.4 of the specification. */
export class PageAnswers {
  readonly #options: PageOptions
  readonly #send: (message: Message) => void
  readonly #stop = new AbortController()
  #visit = new AbortController()
  #hasStarted = false
  #running = 0
  #agreed: Promise<boolean> | undefined
  /** Where the last list of each collection was. */
  readonly #positions = new Map<string, string>()
  readonly #followed = new Set<string>()
  /** Lists and follows of one collection go one after the other, so that no change falls in between. */
  readonly #turns = new Map<string, Promise<unknown>>()

  constructor(options: PageOptions, send: (message: Message) => void) {
    this.#options = options
    this.#send = (message) => {
      if (!this.#stop.signal.aborted) send({ jsonrpc: "2.0", ...message })
    }
    if (options.hasAgreed) this.#agreed = Promise.resolve(true)
  }

  stop(): void {
    this.#stop.abort()
    this.#visit.abort()
  }

  async hear(message: unknown): Promise<void> {
    if (!isObject(message) || message.jsonrpc !== "2.0" || this.#stop.signal.aborted) return
    const { id, method, params } = message
    const isRequest = typeof id === "string" || typeof id === "number"
    if (!isRequest || typeof method !== "string" || !method.startsWith("artifacts/")) return
    if (this.#running >= MOST_AT_ONCE) {
      this.#send({ id, error: failure(new ArtifactError("rate_limited", "Wait for earlier answers first.")) })
      return
    }
    const visit = method === "artifacts/start" ? this.#begin() : this.#visit
    this.#running++
    let answer: Message
    try {
      answer = await this.#answer(method, isObject(params) ? params : {})
    } catch (error) {
      answer = { error: failure(error) }
    } finally {
      this.#running--
    }
    // The page may have been loaded again meanwhile, and then uses the same IDs for something else.
    if (visit === this.#visit) this.#send({ id, ...answer })
  }

  #begin(): AbortController {
    this.#visit.abort()
    this.#visit = new AbortController()
    this.#followed.clear()
    this.#positions.clear()
    return this.#visit
  }

  async #answer(method: string, params: Message): Promise<Message> {
    if (method === "artifacts/start") return { result: await this.#start(params) }
    if (!this.#hasStarted) throw new ArtifactError("invalid", "artifacts/start has to come first")
    const { artifactId, collections, data } = this.#options
    const name = method.slice("artifacts/data/".length)
    if (!method.startsWith("artifacts/data/") || !["list", "follow", "add", "change", "remove"].includes(name)) {
      return { error: { code: -32601, message: "There is no such method." } }
    }
    const collection = textIn(params, "collection")
    if (!Object.hasOwn(collections, collection)) throw new ArtifactError("not_found", "This page has no such collection.")
    const place = { artifactId, collection }
    if (name === "list") return { result: await this.#list(place, params) }
    if (name === "follow") return { result: await this.#follow(place) }

    const write = this.#write(name, place, params, data)
    if (!(await this.#mayWrite())) return { error: declined }
    return { result: await write() }
  }

  async #start({ versions }: Message): Promise<Message> {
    if (!Array.isArray(versions) || !versions.includes(1)) throw new ArtifactError("invalid", "versions: must have 1")
    this.#hasStarted = true
    const { can, me } = this.#options
    // An open question is no answer yet.
    const hasAgreed = await Promise.race([this.#agreed, Promise.resolve(false)])
    return { version: 1, can, features: ["data"], me: { id: me.id, ...(hasAgreed && { name: me.name }) } }
  }

  /** Checks first, so that nobody is asked for something that can't work. */
  #write(name: string, place: Place, params: Message, data: PageData): () => Promise<Message> {
    if (name === "remove") {
      const id = textIn(params, "id")
      return async () => (await data.remove(place, id), {})
    }
    const value = valueIn(params)
    if (name === "add") {
      const key = textIn(params, "key")
      return async () => plain(await data.add(place, { value, key }))
    }
    const { rev } = params
    if (typeof rev !== "number") throw new ArtifactError("invalid", "rev: must be a number")
    const id = textIn(params, "id")
    return async () => plain(await data.change(place, { id, rev, value }))
  }

  /** A no counts until the page is opened again, or it could ask until the person gives in. */
  #mayWrite(): Promise<boolean> {
    this.#agreed ??= this.#options.ask().then((answer) => answer === true, () => false)
    return this.#agreed
  }

  #inTurn<T>(collection: string, run: () => Promise<T>): Promise<T> {
    const turn = (this.#turns.get(collection) ?? Promise.resolve()).then(run, run)
    this.#turns.set(collection, turn)
    return turn
  }

  async #list(place: Place, { cursor }: Message): Promise<Message> {
    const shown = ({ items, next }: { items: PageRecord[]; next?: string }) =>
      ({ items: items.map(plain), ...(next !== undefined && { next }) })
    if (typeof cursor === "string") return shown(await this.#options.data.list(place, { cursor }))
    const visit = this.#visit
    return this.#inTurn(place.collection, async () => {
      const page = await this.#options.data.list(place, {})
      if (visit === this.#visit && page.after !== undefined) this.#positions.set(place.collection, page.after)
      return shown(page)
    })
  }

  async #follow(place: Place): Promise<Message> {
    const { signal } = this.#visit
    return this.#inTurn(place.collection, async () => {
      if (signal.aborted || this.#followed.has(place.collection)) return {}
      const after = this.#positions.get(place.collection) ?? (await this.#newest(place))
      if (signal.aborted) return {}
      this.#followed.add(place.collection)
      void this.#tell(place, after, signal)
      return {}
    })
  }

  async #newest(place: Place): Promise<string> {
    const { after } = await this.#options.data.list(place, {})
    if (after === undefined) throw new Error("The home doesn't say where changes start")
    return after
  }

  async #tell(place: Place, after: string, signal: AbortSignal): Promise<void> {
    const { collection } = place
    let since = after
    let pause = PAUSE
    while (!signal.aborted) {
      const started = performance.now()
      try {
        const news = await this.#options.data.changes(place, { after: since, waitSeconds: WAIT_SECONDS, signal })
        if (signal.aborted) return
        since = news.after
        pause = PAUSE
        if (news.changed.length > 0 || news.removed.length > 0) {
          const params = { collection, changed: news.changed.map(plain), removed: news.removed }
          this.#send({ method: "artifacts/data/changed", params })
        } else if (performance.now() - started < PAUSE) await sleep(PAUSE, signal)
      } catch (error) {
        if (signal.aborted) return
        const code = error instanceof ArtifactError ? error.code : undefined
        const missed = code === "gone" ? await this.#newest(place).catch(() => undefined) : undefined
        if (signal.aborted) return
        if (missed !== undefined) {
          since = missed
          this.#send({ method: "artifacts/data/reload", params: { collection } })
        } else if (code !== undefined && FINAL.has(code)) {
          this.#followed.delete(collection)
          return
        }
        await sleep(pause, signal)
        pause = Math.min(pause * 2, LONGEST_PAUSE)
      }
    }
  }
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  if (signal.aborted) return Promise.resolve()
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms)
    signal.addEventListener("abort", () => (clearTimeout(timer), resolve()), { once: true })
  })
}
