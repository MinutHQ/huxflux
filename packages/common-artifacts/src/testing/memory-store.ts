import { ArtifactError } from "../errors.ts"
import type {
  AddComment, AddCommentResult, ChangeComment, CommentRow, CommentStore,
} from "../server/comment-store.ts"
import type {
  AddRecord, AddRecordResult, ChangeRecord, ChangeRecordResult, RecordNews, RecordPlace, RecordRow, RecordStore,
} from "../server/record-store.ts"
import type { FileRef, StoredFile } from "../server/files.ts"
import type { Action, Caller, Viewer } from "../server/people.ts"
import type {
  AccessibleArtifact, AddResult, AddVersion, ArtifactStore, CreateArtifact, CreateResult, DeleteArtifact, DeleteResult,
  DeleteVersion, DeleteVersionResult, FinishResult, FoundArtifact, KeepFiles, NewUpload, NewVersion, Page, PageRequest,
  Space, VersionRow,
} from "../server/store.ts"
import {
  accessOf, currentOf, mayRead, refusalOf, toSpace, type Entry, type MemorySpace, type VersionContent,
} from "./memory-access.ts"
import { CommentIndex } from "./memory-comments.ts"
import { RecordIndex } from "./memory-records.ts"
import { emptyState, type MemoryState, type UsedKey } from "./memory-state.ts"
import { FileIndex } from "./memory-uploads.ts"

/** `positionOf` has to fall from one item to the next. */
function pageOf<T>(items: T[], { cursor, limit }: PageRequest, positionOf: (item: T) => number): Page<T> {
  if (cursor !== undefined && !/^-?\d{1,15}$/.test(cursor)) {
    throw new ArtifactError("invalid", "cursor: must be the `next` of an earlier page")
  }
  const rest = cursor === undefined ? items : items.filter((item) => positionOf(item) < Number(cursor))
  const page = rest.slice(0, limit)
  const last = page.at(-1)
  return last !== undefined && rest.length > limit ? { items: page, next: String(positionOf(last)) } : { items: page }
}

/**
 * Keeps everything in memory, for tests and as an example. Nothing waits inside a function, so each is all or nothing.
 * An artifact starts private, and only its owner can delete it or a version.
 */
export class MemoryStore implements ArtifactStore, CommentStore, RecordStore {
  readonly #spaces: MemorySpace[]
  readonly #artifacts: MemoryState["artifacts"]
  readonly #deleted: MemoryState["deleted"]
  readonly #keys: MemoryState["keys"]
  readonly #files: FileIndex
  readonly #comments: CommentIndex
  readonly #records: RecordIndex
  readonly #state: MemoryState

  constructor(spaces: MemorySpace[], state = emptyState()) {
    this.#spaces = spaces
    this.#state = state
    this.#artifacts = state.artifacts
    this.#deleted = state.deleted
    this.#keys = state.keys
    this.#comments = new CommentIndex(state.comments)
    this.#records = new RecordIndex({ entries: state.records, positions: state.recordPositions })
    this.#files = new FileIndex(state.files, (key) =>
      this.#contents().some((content) => content.files.some((file) => file.key === key)),
    )
  }

  /** What an app does in its own sharing dialog. `agents` is for those of other systems, also of the owner. */
  share(artifactId: string, personId: string, can: Action[], agents: Action[] = []): void {
    this.#artifacts.get(artifactId)?.shares.set(personId, { can, agents })
  }

  setPublic(artifactId: string, isPublic: boolean): void {
    const entry = this.#artifacts.get(artifactId)
    if (entry) entry.isPublic = isPublic
  }

  async listSpaces(caller: Caller, page: PageRequest): Promise<Page<Space>> {
    const mine = this.#spaces.filter((space) => space.members.includes(caller.person.id))
    return pageOf(mine.map(toSpace), page, (space) => -this.#spaces.findIndex(({ id }) => id === space.id))
  }

  async getSpace(caller: Caller, spaceId: string): Promise<Space | null> {
    const space = this.#spaces.find(({ id }) => id === spaceId)
    return space?.members.includes(caller.person.id) ? toSpace(space) : null
  }

  async listArtifacts(
    caller: Caller,
    page: PageRequest & { space?: string },
  ): Promise<Page<AccessibleArtifact>> {
    const entries = [...this.#artifacts.values()]
      .filter(({ row }) => page.space === undefined || row.space === page.space)
      .filter((entry) => mayRead(caller, accessOf(entry, caller)))
      .sort((one, other) => other.changed - one.changed)
    const { items, ...rest } = pageOf(entries, page, (entry) => entry.changed)
    return { ...rest, items: items.map((entry) => ({ artifact: entry.row, access: accessOf(entry, caller) })) }
  }

  async getArtifact(viewer: Viewer, artifactId: string): Promise<FoundArtifact | null> {
    const deleted = this.#deleted.get(artifactId)
    if (deleted) return { result: "deleted", createdBy: deleted.createdBy, deletedBy: deleted.deletedBy }
    const entry = this.#artifacts.get(artifactId)
    if (!entry) return null
    const access = accessOf(entry, viewer)
    return mayRead(viewer, access) ? { result: "found", artifact: entry.row, access } : null
  }

  async listVersions(artifactId: string, page: PageRequest): Promise<Page<VersionRow>> {
    const history = this.#artifacts.get(artifactId)?.history ?? []
    return pageOf([...history].reverse(), page, (version) => history.indexOf(version))
  }

  async getManifest(artifactId: string, versionId: string): Promise<Uint8Array | "deleted" | null> {
    const content = this.#artifacts.get(artifactId)?.contents.get(versionId)
    return content === null ? "deleted" : (content?.manifest ?? null)
  }

  async getFile(artifactId: string, sha256: string): Promise<StoredFile | null> {
    const contents = [...(this.#artifacts.get(artifactId)?.contents.values() ?? [])]
    return contents.flatMap((content) => content?.files ?? []).find((file) => file.sha256 === sha256) ?? null
  }

  async createArtifact(caller: Caller, { space, version, idempotency }: CreateArtifact): Promise<CreateResult> {
    const key = JSON.stringify([caller.person.id, idempotency.key])
    const used = this.#keys.get(key)
    if (used) return this.#repeat(caller, used, idempotency.request)
    const missing = this.#files.missing(version)
    if (missing.length > 0) return { result: "missing_files", sha256: missing }

    const id = crypto.randomUUID()
    const entry: Entry = {
      row: { id, space: space.id, fileScope: space.fileScope, owner: caller.person, ...currentOf(version) },
      owner: caller.person,
      createdBy: version.by,
      pushedFrom: caller.system?.id,
      isPublic: false,
      shares: new Map(),
      history: [],
      contents: new Map(),
      changed: 0,
    }
    this.#artifacts.set(id, entry)
    this.#keys.set(key, { artifactId: id, request: idempotency.request })
    this.#publish(entry, version, null, caller)
    return { result: "created", artifact: entry.row, access: accessOf(entry, caller) }
  }

  async addVersion(caller: Caller, { artifactId, basedOn, version }: AddVersion): Promise<AddResult> {
    const entry = this.#artifacts.get(artifactId)
    const refused = entry && refusalOf(caller, accessOf(entry, caller))
    if (refused) return refused
    if (!entry || entry.contents.get(version.id) === null) return { result: "gone" }
    const { current } = entry.row
    if (current === version.id) return { result: "unchanged", artifact: entry.row }
    if (current !== basedOn) return { result: "conflict", artifact: entry.row }
    const missing = this.#files.missing(version)
    if (missing.length > 0) return { result: "missing_files", sha256: missing }
    this.#publish(entry, version, basedOn, caller)
    return { result: "added", artifact: entry.row }
  }

  async deleteVersion(caller: Caller, { artifactId, versionId }: DeleteVersion): Promise<DeleteVersionResult> {
    const entry = this.#artifacts.get(artifactId)
    const access = entry && accessOf(entry, caller)
    const refused = access && refusalOf(caller, access, access.mayDelete.versions)
    if (refused) return refused
    const content = entry?.contents.get(versionId)
    if (!entry || content === undefined) return { result: "not_found" }
    if (content === null) return { result: "deleted", unused: [] }
    if (entry.row.current === versionId) return { result: "is_current" }
    entry.contents.set(versionId, null)
    entry.history = entry.history.map((version) => version.id === versionId ? { ...version, deleted: true } : version)
    return { result: "deleted", unused: this.#files.release(content.files.map((file) => file.key)) }
  }

  async deleteArtifact(caller: Caller, { artifactId, by, at }: DeleteArtifact): Promise<DeleteResult> {
    const entry = this.#artifacts.get(artifactId)
    if (!entry) return { result: this.#deleted.has(artifactId) ? "deleted" : "not_found", unused: [] }
    const access = accessOf(entry, caller)
    const refused = refusalOf(caller, access, access.mayDelete.artifact)
    if (refused) return refused
    this.#artifacts.delete(artifactId)
    this.#deleted.set(artifactId, { createdBy: entry.createdBy, deletedBy: by, at })
    this.#comments.delete(this.#comments.of(artifactId))
    this.#records.deleteAll(artifactId)
    const files = [...entry.contents.values()].flatMap((content) => content?.files ?? [])
    return { result: "deleted", unused: this.#files.release(files.map((file) => file.key)) }
  }

  async listComments(artifactId: string, page: PageRequest): Promise<Page<CommentRow>> {
    const { items, ...rest } = pageOf(this.#comments.of(artifactId), page, (entry) => -entry.position)
    return { ...rest, items: items.map(({ row }) => row) }
  }

  async getComment(artifactId: string, commentId: string): Promise<CommentRow | null> {
    return this.#comments.find(artifactId, commentId)?.row ?? null
  }

  async addComment(caller: Caller, input: AddComment): Promise<AddCommentResult> {
    if (!this.#artifacts.has(input.artifactId)) return { result: "not_found" }
    return this.#comments.add(caller, input, ++this.#state.changes)
  }

  async changeComment(_: Caller, input: ChangeComment): Promise<CommentRow | null> {
    return this.#comments.change(input)
  }

  async deleteComment(_: Caller, { artifactId, commentId }: { artifactId: string; commentId: string }): Promise<void> {
    const entry = this.#comments.find(artifactId, commentId)
    if (entry) this.#comments.delete([entry])
  }

  async listRecords(place: RecordPlace, page: PageRequest): Promise<Page<RecordRow>> {
    const { items, ...rest } = pageOf(this.#records.list(place), page, (entry) => -entry.added)
    return { ...rest, items: items.map(({ row }) => row) }
  }

  async getRecord(place: RecordPlace, recordId: string): Promise<RecordRow | null> {
    return this.#records.find(place, recordId)?.row ?? null
  }

  async recordPosition(artifactId: string): Promise<string> {
    return String(this.#records.position(artifactId).newest)
  }

  async listRecordChanges(place: RecordPlace, page: { after: string; limit: number }): Promise<RecordNews | null> {
    return this.#records.news(place, page.after, page.limit)
  }

  async addRecord(caller: Caller, input: AddRecord): Promise<AddRecordResult> {
    return this.#artifacts.has(input.artifactId) ? this.#records.add(caller, input) : { result: "not_found" }
  }

  async changeRecord(_: Caller, input: ChangeRecord): Promise<ChangeRecordResult> {
    return this.#records.change(input)
  }

  async removeRecord(_: Caller, { recordId, at, ...place }: RecordPlace & { recordId: string; at: Date }): Promise<void> {
    this.#records.remove(place, recordId, at)
  }

  async forgetRemovedRecords(removedBefore: Date): Promise<void> {
    this.#records.forgetRemoved(removedBefore)
  }

  async keepFiles({ caller, scope, sha256, at }: KeepFiles): Promise<StoredFile[]> {
    const readable = [...this.#artifacts.values()].filter((entry) => mayRead(caller, accessOf(entry, caller)))
    const contents = readable.flatMap((entry) => [...entry.contents.values()])
    const keys = new Set(contents.flatMap((content) => content?.files.map((file) => file.key) ?? []))
    const rows = sha256.map((hash) => this.#files.ready(scope, hash)).filter((row) => row !== undefined)
    const usable = rows.filter((row) => keys.has(row.key) || this.#files.isHeldBy(row, caller))
    for (const row of usable) this.#files.keep(row, caller, at)
    return usable.map(({ key, sha256: hash, size }) => ({ scope, key, sha256: hash, size }))
  }

  async startUpload(upload: NewUpload): Promise<void> {
    this.#files.start(upload)
  }

  async finishUpload(file: FileRef, size: number): Promise<FinishResult> {
    return this.#files.finish(file, size)
  }

  async markUnusedFiles(request: { before: Date; limit: number }): Promise<FileRef[]> {
    return this.#files.markUnused(request.before, request.limit)
  }

  async forgetFiles(files: FileRef[]): Promise<void> {
    this.#files.forget(files)
  }

  async forgetDeletedArtifacts(deletedBefore: Date): Promise<void> {
    for (const [id, { at }] of this.#deleted) {
      if (at >= deletedBefore) continue
      this.#deleted.delete(id)
      for (const [key, used] of this.#keys) if (used.artifactId === id) this.#keys.delete(key)
    }
  }

  #repeat(caller: Caller, used: UsedKey, request: string): CreateResult {
    const entry = this.#artifacts.get(used.artifactId)
    if (!entry) return { result: "gone" }
    if (used.request !== request) return { result: "key_reused" }
    return { result: "repeated", artifact: entry.row, access: accessOf(entry, caller) }
  }

  #publish(entry: Entry, version: NewVersion, basedOn: string | null, caller: Caller): void {
    const { id, by, createdAt, manifest, files } = version
    entry.row = { ...entry.row, ...currentOf(version) }
    entry.history.push({ id, basedOn, by, createdAt, deleted: false })
    entry.contents.set(id, { manifest: manifest.slice(), files })
    entry.changed = ++this.#state.changes
    this.#files.use(files, caller.person.id)
  }

  #contents(): VersionContent[] {
    const all = [...this.#artifacts.values()].flatMap((entry) => [...entry.contents.values()])
    return all.filter((content) => content !== null)
  }
}
