import { ArtifactError } from "../errors.ts"
import { sha256 } from "../format/sha256.ts"
import { checkedKey, checkedPage, checkedPlace, checkedText, isHash, isId, notFound } from "./checks.ts"
import type { ChangeComment, CommentRow, CommentStore, Place } from "./comment-store.ts"
import type { Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Access, Caller } from "./people.ts"
import { authorOf, isTheirs, rightsOf } from "./rights.ts"
import type { Page, PageRequest } from "./store.ts"

export interface NewComment {
  /** The ID of the version that was open. */
  version: string
  text: string
  place?: Place
  /** With the same one, trying again never adds a second comment. */
  key?: string
}

export interface CommentChange {
  /** Only by whoever wrote it. */
  text?: string
  resolved?: boolean
}

export interface SavedComment {
  result: "created" | "repeated"
  comment: CommentRow
}

const notAllowed = () => new ArtifactError("not_allowed", "Someone else wrote this comment.")

export class Comments<Context> {
  readonly #host: ArtifactHost<Context>
  readonly #gate: Gate<Context>

  constructor(host: ArtifactHost<Context>, gate: Gate<Context>) {
    this.#host = host
    this.#gate = gate
  }

  get #store(): CommentStore<Context> {
    if (this.#host.comments) return this.#host.comments
    throw new ArtifactError("not_found", "There are no comments here.")
  }

  async list(caller: Caller<Context>, artifactId: string, page: Partial<PageRequest> = {}): Promise<Page<CommentRow>> {
    await this.#gate.open(caller, artifactId)
    return this.#store.listComments(artifactId, checkedPage(page))
  }

  async add(caller: Caller<Context>, artifactId: string, input: NewComment): Promise<SavedComment> {
    const { version, key = crypto.randomUUID() } = input
    await this.#gate.open(caller, artifactId, "comment")
    checkedKey(key)
    const [text, place] = [checkedText(input.text), checkedPlace(input.place)]
    await this.#checkVersion(artifactId, version)
    const comment = {
      version, text, ...(place && { place }), by: authorOf(caller), createdAt: this.#now(), resolved: false,
    }
    const request = sha256(new TextEncoder().encode(JSON.stringify([version, text, place ?? null])))
    const added = await this.#store.addComment(caller, { artifactId, comment, idempotency: { key, request } })
    if (added.result === "not_found") throw notFound("artifact")
    if (added.result === "key_reused") {
      throw new ArtifactError("invalid", "This idempotency key was used for another comment.")
    }
    return added
  }

  async #checkVersion(artifactId: string, version: string): Promise<void> {
    const manifest = isHash(version) ? await this.#host.store.getManifest(artifactId, version) : null
    if (manifest === "deleted") throw new ArtifactError("gone", "This version was deleted.")
    if (manifest === null) throw notFound("version")
  }

  async change(caller: Caller<Context>, artifactId: string, commentId: string, change: CommentChange): Promise<CommentRow> {
    const { comment, access } = await this.#find(caller, artifactId, commentId)
    const { resolved } = change
    if (change.text === undefined && resolved === undefined) {
      throw new ArtifactError("invalid", "Send text or resolved.")
    }
    const isAuthor = isTheirs(caller, comment.by)
    if (change.text !== undefined && !isAuthor) throw notAllowed()
    if (!isAuthor && !rightsOf(caller, access).includes("write")) throw notAllowed()
    const text = change.text === undefined ? undefined : checkedText(change.text)
    // Otherwise, trying again would look like another edit.
    const isNew = text !== undefined && text !== comment.text
    const changes: ChangeComment["changes"] = {
      ...(isNew && { text, editedAt: this.#now() }),
      ...(resolved !== undefined && { resolved }),
    }
    if (Object.keys(changes).length === 0) return comment
    const changed = await this.#store.changeComment(caller, { artifactId, commentId, changes })
    if (!changed) throw notFound("comment")
    return changed
  }

  async delete(caller: Caller<Context>, artifactId: string, commentId: string): Promise<void> {
    const { comment, access } = await this.#find(caller, artifactId, commentId)
    if (!isTheirs(caller, comment.by) && !rightsOf(caller, access).includes("write")) throw notAllowed()
    await this.#store.deleteComment(caller, { artifactId, commentId })
  }

  async #find(caller: Caller<Context>, artifactId: string, commentId: string): Promise<{ comment: CommentRow; access: Access }> {
    const { access } = await this.#gate.open(caller, artifactId)
    const comment = isId(commentId) ? await this.#store.getComment(artifactId, commentId) : null
    if (comment?.id !== commentId) throw notFound("comment")
    return { comment, access }
  }

  #now(): Date {
    return this.#host.now?.() ?? new Date()
  }
}
