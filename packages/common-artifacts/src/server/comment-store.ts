import type { Author, Caller } from "./people.ts"
import type { Page, PageRequest } from "./store.ts"

/** Where in the artifact. The numbers of an area are shares of the page, from 0 to 1. */
export type Place =
  | { type: "quote"; text: string }
  | { type: "area"; x: number; y: number; width: number; height: number }

export interface CommentRow {
  /** Yours. Others see it, so it must not have IDs of people in it. */
  id: string
  /** The ID of the version that was open. */
  version: string
  text: string
  place?: Place
  by: Author
  createdAt: Date
  /** Missing if the text is as it was written. */
  editedAt?: Date
  resolved: boolean
}

export interface AddComment {
  artifactId: string
  comment: Omit<CommentRow, "id">
  idempotency: {
    /** Unique only together with the artifact and `caller.person.id`. Forget it together with the comment. */
    key: string
    /** Stands for what was asked. The same key with another one is refused. */
    request: string
  }
}

/** Looks at the key first. */
export type AddCommentResult =
  | { result: "repeated"; comment: CommentRow }
  | { result: "key_reused" }
  /** The artifact was deleted meanwhile. */
  | { result: "not_found" }
  | { result: "created"; comment: CommentRow }

export interface ChangeComment {
  artifactId: string
  commentId: string
  /** Only what is in here changes. */
  changes: Partial<Pick<CommentRow, "text" | "editedAt" | "resolved">>
}

/**
 * Comments, in the same database as the artifacts: `deleteArtifact` has to erase them in the same step. The SDK has
 * asked for the access before. Throw `too_large` if an artifact has more than you want to keep.
 */
export interface CommentStore<Context = unknown> {
  /** The oldest first. */
  listComments(artifactId: string, page: PageRequest): Promise<Page<CommentRow>>
  getComment(artifactId: string, commentId: string): Promise<CommentRow | null>
  addComment(caller: Caller<Context>, input: AddComment): Promise<AddCommentResult>
  /** `null` if it's gone. */
  changeComment(caller: Caller<Context>, input: ChangeComment): Promise<CommentRow | null>
  /** Deleting it again is a success. */
  deleteComment(caller: Caller<Context>, input: { artifactId: string; commentId: string }): Promise<void>
}
