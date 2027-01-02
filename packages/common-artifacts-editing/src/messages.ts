/** What editors and the server say to each other. Ignore a `type` that you don't know. */

/** Somebody who has the document open. */
export interface Editor {
  editor: string
  by: { person?: { name: string }; agent?: { name: string } }
  /** Where they are, such as "Mac". The editor says it about itself. */
  device: string
  /** Anything that the other editors understand. */
  cursor: string | null
}

/** What an editor has from before, if it was connected already. All three, or none. */
export interface Opening {
  document?: string
  editor?: string
  /** Loro's version vector. */
  has?: Uint8Array
}

/** The first event. */
export interface Opened {
  document: string
  editor: string
  kind: "markdown" | "html"
  version: string
  /** In base64, and so is `known`. */
  changes: string
  known: string
  people: Editor[]
}

/** All later events. */
export type News =
  /** `agent` is the name of the agent that did it, so that an app can show its words in another way. */
  | { type: "changed"; changes: string; agent?: string; editor?: string }
  | { type: "people"; people: Editor[] }
  | { type: "cursor"; editor: string; cursor: string | null }
  | { type: "saved"; version: string }
  | { type: "closed"; code: string; message: string; again: boolean }

/** A refusal that the editor is told about. With `not_open`, it connects again. */
export class EditingError extends Error {
  readonly code: string
  readonly status: number

  constructor(code: string, message: string, status = 409) {
    super(message)
    this.name = "EditingError"
    this.code = code
    this.status = status
  }
}

export const notOpen = () => new EditingError("not_open", "This document isn't open here. Open it again.")
