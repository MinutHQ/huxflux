import type {
  AddComment, AddCommentResult, ChangeComment, CommentRow,
} from "../server/comment-store.ts"
import type { Caller } from "../server/people.ts"

export interface CommentEntry {
  artifactId: string
  row: CommentRow
  /** For the order. */
  position: number
  key: string
  request: string
}

/** The comments of all artifacts, by their ID. */
export class CommentIndex {
  readonly #entries: Map<string, CommentEntry>

  constructor(entries: Map<string, CommentEntry>) {
    this.#entries = entries
  }

  of(artifactId: string): CommentEntry[] {
    return [...this.#entries.values()]
      .filter((entry) => entry.artifactId === artifactId)
      .sort((one, other) => one.position - other.position)
  }

  find(artifactId: string, commentId: string): CommentEntry | undefined {
    const entry = this.#entries.get(commentId)
    return entry?.artifactId === artifactId ? entry : undefined
  }

  add(caller: Caller, { artifactId, comment, idempotency }: AddComment, position: number): AddCommentResult {
    const key = JSON.stringify([caller.person.id, idempotency.key])
    const known = this.of(artifactId).find((entry) => entry.key === key)
    if (known && known.request !== idempotency.request) return { result: "key_reused" }
    if (known) return { result: "repeated", comment: known.row }
    const row = { ...comment, id: crypto.randomUUID() }
    this.#entries.set(row.id, { artifactId, row, position, key, request: idempotency.request })
    return { result: "created", comment: row }
  }

  change({ artifactId, commentId, changes }: ChangeComment): CommentRow | null {
    const entry = this.find(artifactId, commentId)
    if (!entry) return null
    entry.row = { ...entry.row, ...changes }
    return entry.row
  }

  delete(entries: CommentEntry[]): void {
    for (const { row } of entries) this.#entries.delete(row.id)
  }
}
