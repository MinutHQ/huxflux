/** A screenshot shown under a What's new note. `src` is a path served by the web app. */
export interface WhatsNewScreenshot {
  src: string
  alt: string
}

/** One user-facing change announced in the What's new dialog after an update. */
export interface WhatsNewNote {
  /** Stable, unique slug. The client remembers which ids it has shown, so never reuse or rename one. */
  id: string
  /** ISO date (YYYY-MM-DD) the change was added. Used for ordering and display. */
  date: string
  title: string
  /** One to three plain sentences on what changed and why it matters to the user. */
  body: string
  /** Required when the change alters the UI. */
  screenshot?: WhatsNewScreenshot
}

export interface UnseenNotesResult<T extends WhatsNewNote> {
  /** Notes to show now, newest first. */
  unseen: T[]
  /** Ids to persist as seen once the user has been shown `unseen`. */
  seenIds: string[]
}
