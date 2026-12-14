# whats-new

Cross-platform types and pure selection logic for the What's new dialog that clients show after an update. The note content itself is client-owned (the web app keeps it in `apps/web/src/domains/whats-new/releaseNotes.ts`).

## Owns

- The `WhatsNewNote` shape (id, date, title, body, optional screenshot)
- The rule for which notes a client shows after it loads

## Public surface

- `whats-new.types.ts`: `WhatsNewNote`, `WhatsNewScreenshot`, `UnseenNotesResult`
- `selectUnseenNotes.ts`: `selectUnseenNotes(notes, seenIds)` returns the notes to show and the ids to store; `sortNewestFirst(notes)` orders notes by date

## Depends on

Nothing.

## Sub-domains

None.

## Quirks

- Tracking is by note id, not by version. Beta and production builds share notes, so a user who saw a note in a beta is not shown it again when production ships.
- `seenIds === null` means a fresh install: nothing is shown and every current note is marked seen. An empty array is a real stored value and shows everything.
