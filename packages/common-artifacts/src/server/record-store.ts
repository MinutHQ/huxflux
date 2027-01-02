import type { Author, Caller } from "./people.ts"
import type { Page, PageRequest } from "./store.ts"

/** Where records are: in one collection of an artifact, as its manifest names it. */
export interface RecordPlace {
  artifactId: string
  collection: string
}

/** What someone has entered in a page. */
export interface RecordRow {
  /** Yours. Others see it, so it must not have IDs of people in it. */
  id: string
  /** Any JSON. */
  value: unknown
  /** Who added it. */
  by: Author
  changedBy?: Author
  /** 1 at first, and one more with each change. */
  rev: number
  createdAt: Date
  /** Whoever entered it was promised that others don't see it. Others don't hear of this field. */
  isPrivate: boolean
}

export interface AddRecord extends RecordPlace {
  record: Omit<RecordRow, "id">
  /** Refuse a second one of `caller.person.id` in this collection, also if an agent has added the first. */
  onePerPerson: boolean
  /** The most that the artifact may have, in all collections together. */
  most: number
  idempotency: {
    /** Unique only together with the place and `caller.person.id`. Forget it when the record is removed. */
    key: string
    /** Stands for what was asked. The same key with another one is refused. */
    request: string
  }
}

/** In the order in which they are checked. */
export type AddRecordResult =
  /** The artifact was deleted meanwhile. */
  | { result: "not_found" }
  | { result: "repeated"; record: RecordRow }
  | { result: "key_reused" }
  | { result: "has_one" }
  | { result: "too_many" }
  | { result: "created"; record: RecordRow }

export interface ChangeRecord extends RecordPlace {
  recordId: string
  /** The one that the caller has seen. */
  rev: number
  /** Raise `rev` by one as well. */
  changes: Pick<RecordRow, "value" | "isPrivate"> & { changedBy: Author }
}

export type ChangeRecordResult =
  | { result: "not_found" }
  /** It has another `rev` by now. */
  | { result: "conflict" }
  | { result: "changed"; record: RecordRow }

export interface RecordNews {
  /** Each record once, as it is now, in the order of the changes. For a removed one, the value doesn't matter. */
  changes: { record: RecordRow; isRemoved: boolean }[]
  /** The position of the last one. If there are none, the newest position. */
  after: string
  /** There are more behind `after`. */
  hasMore: boolean
}

/**
 * What pages save, in the same database as the artifacts: `deleteArtifact` has to erase it in the same step.
 *
 * Each addition, change and removal gets the next position of its artifact. **They have to become visible in this
 * order,** so lock the artifact's row before you take one. The SDK decides who may do what.
 */
export interface RecordStore<Context = unknown> {
  /** The oldest first, without removed ones. */
  listRecords(place: RecordPlace, page: PageRequest): Promise<Page<RecordRow>>
  /** `null` also for a removed one. */
  getRecord(place: RecordPlace, recordId: string): Promise<RecordRow | null>
  /** The newest position. Others can read it. */
  recordPosition(artifactId: string): Promise<string>
  /**
   * What has changed behind the position `after`, at most `limit`. `null` if removals since then are already forgotten.
   * It's from the client, so throw `invalid` if it isn't a position.
   */
  listRecordChanges(place: RecordPlace, page: { after: string; limit: number }): Promise<RecordNews | null>
  addRecord(caller: Caller<Context>, input: AddRecord): Promise<AddRecordResult>
  /** Checks `rev` in the same step, so of two at once only one succeeds. */
  changeRecord(caller: Caller<Context>, input: ChangeRecord): Promise<ChangeRecordResult>
  /** Erases the value, and keeps the rest so that others hear of it. Removing it again is a success. */
  removeRecord(caller: Caller<Context>, input: RecordPlace & { recordId: string; at: Date }): Promise<void>
  /** Forgets those that were removed before this. */
  forgetRemovedRecords(removedBefore: Date): Promise<void>
  /**
   * Optional. Resolves when something may have changed in this artifact, or never. Without it, the SDK asks for
   * `recordPosition` once a second while someone waits, once for each artifact.
   */
  whenRecordsChange?(artifactId: string, signal: AbortSignal): Promise<void>
}
