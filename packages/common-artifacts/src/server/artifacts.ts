import type { SealedManifest } from "../format/manifest.ts"
import type { Destination, Publication } from "../publication.ts"
import type { CommentRow } from "./comment-store.ts"
import { Comments, type CommentChange, type NewComment, type SavedComment } from "./comments.ts"
import { Gate, type Artifact } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller, Viewer } from "./people.ts"
import { publish } from "./publish.ts"
import { Publishing, type NewArtifact, type NextVersion, type Saved } from "./publishing.ts"
import type { RecordPlace, RecordRow } from "./record-store.ts"
import { Records, type NewRecord, type RecordChange, type RecordChanges, type RecordPage } from "./records.ts"
import { Reading, type OpenFile } from "./reading.ts"
import type { Page, PageRequest, Space, VersionRow } from "./store.ts"
import { Trash } from "./trash.ts"
import { Uploads, type FileToSend } from "./uploads.ts"

/**
 * What your own code calls, for your app and for the tools of your agents. Each one checks access first, and throws an
 * `ArtifactError` for a refusal. All IDs are your own.
 */
export interface Artifacts<Context = unknown> {
  listSpaces(caller: Caller<Context>, page?: Partial<PageRequest>): Promise<Page<Space>>
  /** The most recently changed first. */
  list(caller: Caller<Context>, page?: Partial<PageRequest> & { space?: string }): Promise<Page<Artifact>>
  get(viewer: Viewer<Context>, artifactId: string): Promise<Artifact>
  /** The newest first. */
  listVersions(viewer: Viewer<Context>, artifactId: string, page?: Partial<PageRequest>): Promise<Page<VersionRow>>
  readVersion(viewer: Viewer<Context>, artifactId: string, versionId: string): Promise<SealedManifest>
  /** A file of any version of this artifact. */
  openFile(viewer: Viewer<Context>, artifactId: string, sha256: string): Promise<OpenFile>

  /** Everything for a new artifact or version in one call. */
  publish(caller: Caller<Context>, publication: Publication): Promise<Saved>
  /** Which files have to be sent before `create` or `addVersion`. */
  missing(caller: Caller<Context>, to: Destination, sha256: string[]): Promise<string[]>
  upload(
    caller: Caller<Context>,
    to: Destination,
    file: FileToSend,
    content: ReadableStream<Uint8Array>,
  ): Promise<void>
  create(caller: Caller<Context>, input: NewArtifact): Promise<Saved>
  addVersion(caller: Caller<Context>, input: NextVersion): Promise<Saved>

  /** Erases a version that should never have been published. The current one can't be deleted. */
  deleteVersion(caller: Caller<Context>, artifactId: string, versionId: string): Promise<void>
  /** Deleting it again is a success. */
  deleteArtifact(caller: Caller<Context>, artifactId: string): Promise<void>

  /** The oldest first. The next four only work if the host has `comments`. */
  listComments(caller: Caller<Context>, artifactId: string, page?: Partial<PageRequest>): Promise<Page<CommentRow>>
  addComment(caller: Caller<Context>, artifactId: string, comment: NewComment): Promise<SavedComment>
  /** Its text only by whoever wrote it. Those who may change the artifact can mark it as resolved. */
  changeComment(caller: Caller<Context>, artifactId: string, commentId: string, change: CommentChange): Promise<CommentRow>
  /** By whoever wrote it, and by those who may change the artifact. */
  deleteComment(caller: Caller<Context>, artifactId: string, commentId: string): Promise<void>

  /** What a page has saved, the oldest first. The next five only work if the host has `data`. */
  listRecords(caller: Caller<Context>, place: RecordPlace, page?: Partial<PageRequest>): Promise<RecordPage>
  /**
   * What has changed since `after`. With `waitSeconds`, it answers as soon as there is something, or after at most 50
   * seconds. If it fails with `gone`, load the list again.
   */
  recordChanges(
    caller: Caller<Context>,
    place: RecordPlace,
    since: { after: string; waitSeconds?: number; signal?: AbortSignal },
  ): Promise<RecordChanges>
  addRecord(
    caller: Caller<Context>,
    place: RecordPlace,
    record: NewRecord,
  ): Promise<{ result: "created" | "repeated"; record: RecordRow }>
  /** Fails with `conflict` if someone else has changed it since. */
  changeRecord(caller: Caller<Context>, place: RecordPlace, change: RecordChange): Promise<RecordRow>
  removeRecord(caller: Caller<Context>, place: RecordPlace, recordId: string): Promise<void>

  /**
   * Deletes files that nothing has used for a day, and forgets artifacts that were deleted 30 days ago. Call it on a
   * schedule, such as every hour.
   */
  cleanUp(): Promise<{ deletedFiles: number }>
}

export function createArtifacts<Context = unknown>(host: ArtifactHost<Context>): Artifacts<Context> {
  const gate = new Gate(host)
  const trash = new Trash(host)
  const reading = new Reading(host, gate)
  const uploads = new Uploads(host, gate, trash)
  const comments = new Comments(host, gate)
  const records = new Records(host, gate)
  const publishing = new Publishing(host, gate, trash)
  return {
    listSpaces: (caller, page) => reading.listSpaces(caller, page),
    list: (caller, page) => reading.list(caller, page),
    get: (viewer, id) => reading.get(viewer, id),
    listVersions: (viewer, id, page) => reading.listVersions(viewer, id, page),
    readVersion: (viewer, id, version) => reading.readVersion(viewer, id, version),
    openFile: (viewer, id, sha256) => reading.openFile(viewer, id, sha256),
    publish: (caller, publication) => publish({ host, gate, uploads, publishing }, caller, publication),
    missing: (caller, to, sha256) => uploads.missing(caller, to, sha256),
    upload: (caller, to, file, content) => uploads.upload(caller, to, file, content),
    create: (caller, input) => publishing.create(caller, input),
    addVersion: (caller, input) => publishing.add(caller, input),
    deleteVersion: (caller, id, version) => publishing.deleteVersion(caller, id, version),
    deleteArtifact: (caller, id) => publishing.deleteArtifact(caller, id),
    listComments: (caller, id, page) => comments.list(caller, id, page),
    addComment: (caller, id, comment) => comments.add(caller, id, comment),
    changeComment: (caller, id, comment, change) => comments.change(caller, id, comment, change),
    deleteComment: (caller, id, comment) => comments.delete(caller, id, comment),
    listRecords: (caller, place, page) => records.list(caller, place, page),
    recordChanges: (caller, place, since) => records.changes(caller, place, since),
    addRecord: (caller, place, record) => records.add(caller, place, record),
    changeRecord: (caller, place, change) => records.change(caller, place, change),
    removeRecord: (caller, place, id) => records.remove(caller, place, id),
    cleanUp: () => trash.cleanUp(),
  }
}
