import type { Author } from "./server/people.ts"

/** The codes of the protocol. They never change. */
export type ErrorCode =
  | "invalid"
  | "not_signed_in"
  | "not_allowed"
  | "not_found"
  | "gone"
  | "conflict"
  | "missing_files"
  | "too_large"
  /** Only over HTTP, for a part behind the end of a file. */
  | "invalid_range"
  | "rate_limited"
  | "internal"

export interface ErrorDetails {
  /** With `rate_limited`. */
  retryAfterSeconds?: number
  /** With `missing_files`. */
  sha256?: string[]
  /** With `conflict`: the ID of the current version. */
  current?: string
  /** With `conflict`: who published it. */
  updatedBy?: Author
}

/**
 * A refusal that the caller is told about, with this message. A host can throw it from any of its functions, such as
 * `too_large` when someone has no space left. Every other error becomes `internal`, without details.
 */
export class ArtifactError extends Error {
  readonly code: ErrorCode
  readonly details: ErrorDetails

  constructor(code: ErrorCode, message: string, details: ErrorDetails = {}) {
    super(message)
    this.name = "ArtifactError"
    this.code = code
    this.details = details
  }
}
