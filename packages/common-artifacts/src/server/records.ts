import { ArtifactError } from "../errors.ts"
import { readManifest, type Collection } from "../format/manifest.ts"
import { sha256 } from "../format/sha256.ts"
import { recordLimits } from "../limits.ts"
import { checkedKey, checkedPage, checkedValue, isId, notFound } from "./checks.ts"
import type { Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller } from "./people.ts"
import { mayAdd, mayChange, mayRemove, maySee, type Actor, type Verdict } from "./record-rules.ts"
import type { RecordPlace, RecordRow, RecordStore } from "./record-store.ts"
import { authorOf, rightsOf } from "./rights.ts"
import type { Page, PageRequest } from "./store.ts"
import { Looks, Waiting } from "./waiting.ts"

export interface RecordPage extends Page<RecordRow> {
  /** Only on the first page: where to go on with `recordChanges`, so that nothing falls in between. */
  after?: string
}

export interface RecordChanges {
  /** New and changed ones, as they are now. */
  changed: RecordRow[]
  /** Their IDs. */
  removed: string[]
  /** For the next call. */
  after: string
}

export interface NewRecord {
  /** Any JSON. */
  value: unknown
  /** With the same one, trying again never adds a second record. */
  key?: string
}

export interface RecordChange {
  id: string
  /** The one that the caller has seen. */
  rev: number
  value: unknown
}

const BATCH = 200
const MOST_REMEMBERED = 200

interface Asked extends Actor {
  rules: Collection
  store: RecordStore
}

function check(verdict: Verdict): void {
  if (verdict === "not_found") throw notFound("record")
  if (verdict === "not_allowed") throw new ArtifactError("not_allowed", "You can see this record, but not change it.")
}

export class Records<Context> {
  readonly #host: ArtifactHost<Context>
  readonly #gate: Gate<Context>
  readonly #looks = new Looks()
  /** What each version says about its data. A version never changes, so this is right for as long as it's here. */
  readonly #collections = new Map<string, Record<string, Collection>>()

  constructor(host: ArtifactHost<Context>, gate: Gate<Context>) {
    this.#host = host
    this.#gate = gate
  }

  async list(caller: Caller<Context>, place: RecordPlace, page: Partial<PageRequest> = {}): Promise<RecordPage> {
    const { store, ...asked } = await this.#asked(caller, place)
    let request = checkedPage(page)
    // Before the list, so that a change in between comes again and isn't lost.
    const after = request.cursor === undefined ? { after: await store.recordPosition(place.artifactId) } : {}
    for (;;) {
      const { items, next } = await store.listRecords(place, request)
      const visible = items.filter((record) => maySee(asked.rules, asked, record))
      if (visible.length > 0 || next === undefined) return { items: visible, ...(next !== undefined && { next }), ...after }
      request = { ...request, cursor: next }
    }
  }

  /** Answers as soon as there is something that the caller may see, or when the time is over. */
  async changes(
    caller: Caller<Context>,
    place: RecordPlace,
    { after, waitSeconds = 0, signal }: { after: string; waitSeconds?: number; signal?: AbortSignal },
  ): Promise<RecordChanges> {
    let { cursor: since = "" } = checkedPage({ cursor: after })
    const waiting = new Waiting(waitSeconds, this.#host.longestWaitSeconds, signal)
    try {
      for (;;) {
        // Each time, because the access can be taken away meanwhile.
        const { store, ...asked } = await this.#asked(caller, place)
        const heard = waiting.hear(store, place.artifactId)
        const news = await store.listRecordChanges(place, { after: since, limit: BATCH })
        if (!news) throw new ArtifactError("gone", "These changes are already forgotten. Load the list again.")
        since = news.after
        const visible = news.changes.filter(({ record }) => maySee(asked.rules, asked, record))
        if (visible.length > 0 || (!news.hasMore && waiting.isOver)) {
          return {
            changed: visible.filter(({ isRemoved }) => !isRemoved).map(({ record }) => record),
            removed: visible.filter(({ isRemoved }) => isRemoved).map(({ record }) => record.id),
            after: since,
          }
        }
        if (!news.hasMore) await waiting.next(heard, this.#looks, store, place.artifactId, since)
      }
    } finally {
      waiting.stop()
    }
  }

  async add(caller: Caller<Context>, place: RecordPlace, { value, key = crypto.randomUUID() }: NewRecord) {
    const { store, ...asked } = await this.#asked(caller, place)
    if (!mayAdd(asked.rules, asked)) throw new ArtifactError("not_allowed", "You can't add something here.")
    checkedKey(key)
    const limits = recordLimits(this.#host.limits)
    const written = checkedValue(value, limits.recordBytes)
    const added = await store.addRecord(caller, {
      ...place,
      // As it comes back later, also if your own code gives something else than plain JSON.
      record: { value: JSON.parse(written) as unknown, by: authorOf(caller), rev: 1, createdAt: this.#now(), isPrivate: asked.rules.see === "own" },
      onePerPerson: asked.rules.onePerPerson === true,
      most: limits.records,
      idempotency: { key, request: sha256(new TextEncoder().encode(written)) },
    })
    switch (added.result) {
      case "not_found":
        throw notFound("artifact")
      case "key_reused":
        throw new ArtifactError("invalid", "This idempotency key was used for another record.")
      case "has_one":
        throw new ArtifactError("conflict", "This person has added one already, or one of their agents has.")
      case "too_many":
        throw new ArtifactError("too_large", `This artifact has ${limits.records} records already.`)
      default:
        // An agent may not see what its person has sent with this key.
        if (!maySee(asked.rules, asked, added.record)) throw new ArtifactError("invalid", "This idempotency key was already used.")
        return added
    }
  }

  async change(caller: Caller<Context>, place: RecordPlace, { id, rev, value }: RecordChange): Promise<RecordRow> {
    const { store, ...asked } = await this.#asked(caller, place)
    const record = await this.#find(store, place, id)
    check(mayChange(asked.rules, asked, record))
    const written = checkedValue(value, recordLimits(this.#host.limits).recordBytes)
    // Whoever changes it now is promised what the collection says now, and that has to last.
    const changes = { value: JSON.parse(written) as unknown, changedBy: authorOf(caller), isPrivate: record.isPrivate || asked.rules.see === "own" }
    const changed = await store.changeRecord(caller, { ...place, recordId: id, rev, changes })
    if (changed.result === "not_found") throw notFound("record")
    if (changed.result === "conflict") {
      throw new ArtifactError("conflict", "Someone has changed this record since. Load it again.")
    }
    return changed.record
  }

  async remove(caller: Caller<Context>, place: RecordPlace, id: string): Promise<void> {
    const { store, ...asked } = await this.#asked(caller, place)
    check(mayRemove(asked.rules, asked, await this.#find(store, place, id)))
    await store.removeRecord(caller, { ...place, recordId: id, at: this.#now() })
  }

  async #find(store: RecordStore, place: RecordPlace, id: string): Promise<RecordRow> {
    const record = isId(id) ? await store.getRecord(place, id) : null
    if (record?.id !== id) throw notFound("record")
    return record
  }

  /** Who asks, with the rules of the current version. */
  async #asked(caller: Caller<Context>, { artifactId, collection }: RecordPlace): Promise<Asked> {
    const { artifact, access } = await this.#gate.open(caller, artifactId)
    const { data: store } = this.#host
    const collections = store ? await this.#collectionsOf(artifactId, artifact.current) : {}
    const rules = Object.hasOwn(collections, collection) ? collections[collection] : undefined
    if (!store || !rules) throw new ArtifactError("not_found", "This page saves nothing with this name.")
    return { store: store as RecordStore, rules, caller, rights: rightsOf(caller, access) }
  }

  async #collectionsOf(artifactId: string, version: string): Promise<Record<string, Collection>> {
    const known = this.#collections.get(version)
    if (known) return known
    const bytes = await this.#host.store.getManifest(artifactId, version)
    if (!(bytes instanceof Uint8Array)) throw new Error(`The database has no manifest for the current version ${version}.`)
    const data = readManifest(bytes, version).manifest.data ?? {}
    const [oldest] = this.#collections.keys()
    if (oldest !== undefined && this.#collections.size >= MOST_REMEMBERED) this.#collections.delete(oldest)
    this.#collections.set(version, data)
    return data
  }

  #now(): Date {
    return this.#host.now?.() ?? new Date()
  }
}
