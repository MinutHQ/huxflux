import type { FileRef, StoredFile } from "./files.ts"
import type { Access, Author, Caller, Person, Viewer } from "./people.ts"

export interface PageRequest {
  /**
   * From your own last page, but sent by the client: check it, and throw `invalid` if it isn't one. Others can read it,
   * so it must not have IDs of people in it.
   */
  cursor?: string
  /** Return at most this many. */
  limit: number
}

export interface Page<T> {
  items: T[]
  /** Missing on the last page. */
  next?: string
}

/** Where people keep artifacts, such as a team or a project. If you have no such places, return a single one. */
export interface Space {
  id: string
  name: string
  /** Whether this caller may create artifacts here. */
  canPush: boolean
  /** Where its files are kept. Use the same one for all spaces that an artifact can be moved between. */
  fileScope: string
}

export interface ArtifactRow {
  id: string
  space: string
  fileScope: string
  /** Title and kind of the current version. */
  title: string
  kind: string
  /** The ID of the current version. */
  current: string
  /** When the current version was published. */
  updatedAt: Date
  updatedBy: Author
  /** Whoever is responsible, if you have that. */
  owner?: Person
}

export interface AccessibleArtifact {
  artifact: ArtifactRow
  access: Access
}

/** What stays of a deleted artifact, so that those who know it hear that it's gone. */
export interface DeletedArtifact {
  createdBy: Author
  deletedBy: Author
}

export type FoundArtifact =
  | ({ result: "found" } & AccessibleArtifact)
  | ({ result: "deleted" } & DeletedArtifact)

/** One entry of the history. Going back to an earlier version adds an entry with the same `id` again. */
export interface VersionRow {
  id: string
  /** The version that was current before. `null` for the first. */
  basedOn: string | null
  by: Author
  createdAt: Date
  deleted: boolean
}

/** A version that was already checked. */
export interface NewVersion {
  /** The SHA-256 of `manifest`. */
  id: string
  /** Keep exactly these bytes. */
  manifest: Uint8Array
  title: string
  kind: string
  /** Each file once, also if the manifest has it under several paths. They can be cleaned up until you save them. */
  files: StoredFile[]
  /** Hashes of files that this caller can't use. If there are any, the answer can't be `created` or `added`. */
  missing: string[]
  /** Save this as the author. It's made from the caller. */
  by: Author
  createdAt: Date
}

export interface CreateArtifact {
  space: Space
  version: NewVersion
  idempotency: {
    /** Chosen by the client, and unique only together with `caller.person.id`. */
    key: string
    /** Stands for what was asked. The same key with another one is refused. */
    request: string
  }
}

/**
 * Your own check in the same step as the save, because access can change after the SDK has asked for it. You don't have
 * to repeat the check of the SDK.
 */
export type Refused =
  /** The caller may not see it anymore. */
  | { result: "not_found" }
  | { result: "not_allowed" }

export type CreateResult =
  | Refused
  | ({ result: "created" } & AccessibleArtifact)
  /** The key was used for the same request before. */
  | ({ result: "repeated" } & AccessibleArtifact)
  /** The key was used for another request. */
  | { result: "key_reused" }
  /** The artifact of this key was deleted. */
  | { result: "gone" }
  /** The hashes of `missing`, and of those in `files` that were cleaned up. */
  | { result: "missing_files"; sha256: string[] }

export interface AddVersion {
  artifactId: string
  basedOn: string
  version: NewVersion
}

/** In the order in which they are checked. Only `added` changes anything. */
export type AddResult =
  | Refused
  /** The artifact was deleted, or this version of it. */
  | { result: "gone" }
  /** It is the current version already, whatever `basedOn` is. */
  | { result: "unchanged"; artifact: ArtifactRow }
  /** `basedOn` isn't the current version. Returns the artifact as it is now. */
  | { result: "conflict"; artifact: ArtifactRow }
  /** As in `CreateResult`. */
  | { result: "missing_files"; sha256: string[] }
  | { result: "added"; artifact: ArtifactRow }

export interface DeleteArtifact {
  artifactId: string
  /** Save who did it. It's made from the caller. */
  by: Author
  at: Date
}

export interface DeleteVersion extends DeleteArtifact {
  versionId: string
}

/** Files that nothing uses anymore, and that nobody can use from now on. */
export type DeleteResult = Refused | { result: "deleted"; unused: FileRef[] }

/** `not_found` also if there is no such version. */
export type DeleteVersionResult = DeleteResult | { result: "is_current" }

export interface KeepFiles<Context = unknown> {
  caller: Caller<Context>
  scope: string
  sha256: string[]
  at: Date
}

export interface NewUpload<Context = unknown> {
  /** Save whether an agent sent it. What a person sent themselves isn't there for their agents. */
  caller: Caller<Context>
  file: FileRef
  sha256: string
  at: Date
}

export type FinishResult =
  /** The new file is used from now on. */
  | "kept"
  /** This scope has the same content already, so the new file is deleted. */
  | "duplicate"
  /** It took so long that the file was cleaned up. */
  | "expired"

/**
 * The database. **Each function is all or nothing,** also when two run at once. IDs that come from a client can be any
 * text. See the README for what the database needs.
 */
export interface ArtifactStore<Context = unknown> {
  /** Those that the caller may see, in any order that stays the same. */
  listSpaces(caller: Caller<Context>, page: PageRequest): Promise<Page<Space>>
  /**
   * `null` if the caller may not see it. Also return it to someone who can only change an artifact in it, with `canPush`
   * as `false`. Otherwise they can't send files for a new version from another system.
   */
  getSpace(caller: Caller<Context>, spaceId: string): Promise<Space | null>

  /**
   * Those that the caller may read, the most recently changed first. If an agent asks, those that agents of this person
   * may read. Filter in the database, so that pages are full.
   */
  listArtifacts(caller: Caller<Context>, page: PageRequest & { space?: string }): Promise<Page<AccessibleArtifact>>
  /**
   * Asked on every call, so a change of access counts at once. `null` if it doesn't exist or the viewer may not see it.
   * Return a deleted one for everyone: the SDK checks who may know.
   */
  getArtifact(viewer: Viewer<Context>, artifactId: string): Promise<FoundArtifact | null>

  /** The newest first. */
  listVersions(artifactId: string, page: PageRequest): Promise<Page<VersionRow>>
  getManifest(artifactId: string, versionId: string): Promise<Uint8Array | "deleted" | null>
  /** A file of any version that isn't deleted. */
  getFile(artifactId: string, sha256: string): Promise<StoredFile | null>

  /**
   * Saves the artifact, its first version, the use of its files and the key. You choose the ID, the owner and who has
   * access. Return the access of the caller, also if it's empty by now for a key that was used before.
   *
   * Looks at the key first, so the order is `gone`, `key_reused`, `repeated`, your own check, `missing_files`,
   * `created`.
   */
  createArtifact(caller: Caller<Context>, input: CreateArtifact): Promise<CreateResult>
  /**
   * Checks in this order: your own check, `gone`, `unchanged`, `conflict`, `missing_files`, `added`. All checks are in
   * the same step as the save, so of two editors at once only one can succeed.
   */
  addVersion(caller: Caller<Context>, input: AddVersion): Promise<AddResult>
  /** Erases the manifest and marks every entry with this ID as deleted. Deleting it again is a success. */
  deleteVersion(caller: Caller<Context>, input: DeleteVersion): Promise<DeleteVersionResult>
  /**
   * Erases everything that belongs to it, except what `DeletedArtifact` and its key need. Deleting it again is a success
   * that changes nothing.
   */
  deleteArtifact(caller: Caller<Context>, input: DeleteArtifact): Promise<DeleteResult>

  /**
   * Returns those files of this scope that the caller can use, and notes in the same step that they are about to. That
   * keeps them from being cleaned up for another day.
   *
   * The caller can use what this person sent or noted, and what is in artifacts that the caller may read. **Never return
   * others.** Someone could find out what files other people have.
   */
  keepFiles(request: KeepFiles<Context>): Promise<StoredFile[]>
  /** Comes before the content, so that an interrupted upload is cleaned up as well. */
  startUpload(upload: NewUpload<Context>): Promise<void>
  /** The content is complete, and its hash is right. */
  finishUpload(file: FileRef, size: number): Promise<FinishResult>

  /**
   * Finds files that no version uses and that nobody sent or kept since `before`, also unfinished ones. Marks them in
   * the same step, so that nobody can use them from now on. Returns those marked earlier as well, until they are
   * forgotten.
   */
  markUnusedFiles(request: { before: Date; limit: number }): Promise<FileRef[]>
  /** Their content is deleted. Only forget unfinished and marked ones. */
  forgetFiles(files: FileRef[]): Promise<void>
  /** Forgets artifacts that were deleted before this, with their keys. */
  forgetDeletedArtifacts(deletedBefore: Date): Promise<void>
}
