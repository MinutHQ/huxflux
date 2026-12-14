import type { UnseenNotesResult, WhatsNewNote } from "./whats-new.types.js"

/**
 * Decides which What's new notes to show after the client loads.
 *
 * `seenIds` is what the client stored last time, or null when nothing was
 * stored (a fresh install). A fresh install shows nothing and marks every
 * current note as seen, so only changes that arrive with a later update are
 * announced. Ids already seen stay in the result, so switching to an older
 * build and back does not show the same notes twice.
 */
export function selectUnseenNotes<T extends WhatsNewNote>(
  notes: readonly T[],
  seenIds: readonly string[] | null,
): UnseenNotesResult<T> {
  const currentIds = notes.map((note) => note.id)
  if (seenIds === null) return { unseen: [], seenIds: currentIds }

  const seen = new Set(seenIds)
  const unseen = sortNewestFirst(notes.filter((note) => !seen.has(note.id)))
  return { unseen, seenIds: [...new Set([...seenIds, ...currentIds])] }
}

/** Newest first by date; notes on the same date keep their listed order. */
export function sortNewestFirst<T extends WhatsNewNote>(notes: readonly T[]): T[] {
  return notes
    .map((note, index) => ({ note, index }))
    .sort((a, b) => (a.note.date === b.note.date ? a.index - b.index : a.note.date < b.note.date ? 1 : -1))
    .map(({ note }) => note)
}
