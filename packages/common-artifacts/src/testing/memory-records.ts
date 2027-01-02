import { ArtifactError } from "../errors.ts"
import type { Caller } from "../server/people.ts"
import type {
  AddRecord, AddRecordResult, ChangeRecord, ChangeRecordResult, RecordNews, RecordPlace, RecordRow,
} from "../server/record-store.ts"

export interface RecordEntry extends RecordPlace {
  row: RecordRow
  /** The position of when it was added, for the order of the list. */
  added: number
  /** The position of its last change. */
  changed: number
  removedAt?: Date
  person: string
  key: string | null
  request: string
}

export interface RecordState {
  entries: Map<string, RecordEntry>
  /** By artifact: the newest position, and the last one with a removal that is forgotten. */
  positions: Map<string, { newest: number; forgotten: number }>
}

/** The records of all artifacts, by their ID. */
export class RecordIndex {
  readonly #entries: RecordState["entries"]
  readonly #positions: RecordState["positions"]

  constructor({ entries, positions }: RecordState) {
    this.#entries = entries
    this.#positions = positions
  }

  position(artifactId: string) {
    return this.#positions.get(artifactId) ?? { newest: 0, forgotten: 0 }
  }

  #next(artifactId: string): number {
    const { newest, forgotten } = this.position(artifactId)
    this.#positions.set(artifactId, { newest: newest + 1, forgotten })
    return newest + 1
  }

  #in({ artifactId, collection }: RecordPlace): RecordEntry[] {
    return [...this.#entries.values()].filter((entry) => entry.artifactId === artifactId && entry.collection === collection)
  }

  list(place: RecordPlace): RecordEntry[] {
    return this.#in(place).filter(({ removedAt }) => !removedAt).sort((one, other) => one.added - other.added)
  }

  find({ artifactId, collection }: RecordPlace, recordId: string): RecordEntry | undefined {
    const entry = this.#entries.get(recordId)
    return entry?.artifactId === artifactId && entry.collection === collection && !entry.removedAt ? entry : undefined
  }

  news(place: RecordPlace, after: string, limit: number): RecordNews | null {
    const { newest, forgotten } = this.position(place.artifactId)
    const since = /^\d{1,15}$/.test(after) ? Number(after) : Number.NaN
    if (Number.isNaN(since) || since > newest) throw new ArtifactError("invalid", "after: must be from an earlier answer")
    if (since < forgotten) return null
    const all = this.#in(place).filter(({ changed }) => changed > since).sort((one, other) => one.changed - other.changed)
    const some = all.slice(0, limit)
    const hasMore = all.length > some.length
    const changes = some.map(({ row, removedAt }) => ({ record: row, isRemoved: removedAt !== undefined }))
    return { changes, after: String(hasMore ? some.at(-1)?.changed : newest), hasMore }
  }

  add({ person }: Caller, input: AddRecord): AddRecordResult {
    const { artifactId, collection, record, onePerPerson, most, idempotency: { key, request } } = input
    const theirs = this.list(input).filter((entry) => entry.person === person.id)
    const known = theirs.find((entry) => entry.key === key)
    if (known) return known.request === request ? { result: "repeated", record: known.row } : { result: "key_reused" }
    if (onePerPerson && theirs.length > 0) return { result: "has_one" }
    const count = [...this.#entries.values()].filter((entry) => entry.artifactId === artifactId && !entry.removedAt).length
    if (count >= most) return { result: "too_many" }
    const row = { ...record, id: crypto.randomUUID() }
    const position = this.#next(artifactId)
    this.#entries.set(row.id, { artifactId, collection, row, added: position, changed: position, person: person.id, key, request })
    return { result: "created", record: row }
  }

  change({ recordId, rev, changes, ...place }: ChangeRecord): ChangeRecordResult {
    const entry = this.find(place, recordId)
    if (!entry) return { result: "not_found" }
    if (entry.row.rev !== rev) return { result: "conflict" }
    entry.row = { ...entry.row, ...changes, rev: rev + 1 }
    entry.changed = this.#next(place.artifactId)
    return { result: "changed", record: entry.row }
  }

  remove(place: RecordPlace, recordId: string, at: Date): void {
    const entry = this.find(place, recordId)
    if (!entry) return
    entry.row = { ...entry.row, value: null }
    entry.changed = this.#next(place.artifactId)
    entry.removedAt = at
    entry.key = null
  }

  forgetRemoved(before: Date): void {
    for (const [id, { artifactId, removedAt, changed }] of this.#entries) {
      if (!removedAt || removedAt >= before) continue
      this.#entries.delete(id)
      const { newest, forgotten } = this.position(artifactId)
      this.#positions.set(artifactId, { newest, forgotten: Math.max(forgotten, changed) })
    }
  }

  deleteAll(artifactId: string): void {
    for (const [id, entry] of this.#entries) if (entry.artifactId === artifactId) this.#entries.delete(id)
    this.#positions.delete(artifactId)
  }
}
