import type { DeletedArtifact } from "../server/store.ts"
import type { Entry } from "./memory-access.ts"
import type { CommentEntry } from "./memory-comments.ts"
import type { RecordState } from "./memory-records.ts"
import type { FileRow } from "./memory-uploads.ts"

export interface UsedKey {
  artifactId: string
  request: string
}

interface Tombstone extends DeletedArtifact {
  at: Date
}

/** All that a memory store knows. Each map is like a table. */
export interface MemoryState {
  artifacts: Map<string, Entry>
  deleted: Map<string, Tombstone>
  keys: Map<string, UsedKey>
  files: Map<string, FileRow>
  comments: Map<string, CommentEntry>
  records: RecordState["entries"]
  recordPositions: RecordState["positions"]
  changes: number
}

export const emptyState = (): MemoryState =>
  ({ artifacts: new Map(), deleted: new Map(), keys: new Map(), files: new Map(), comments: new Map(), records: new Map(),
    recordPositions: new Map(), changes: 0 })
