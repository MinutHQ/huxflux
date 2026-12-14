# whats-new

The What's new dialog: after an update, the app opens a window listing the user-facing changes the user has not seen yet, with screenshots for changes to the UI.

## Owns

- The list of announced changes (`releaseNotes.ts`) and their screenshots in `apps/web/public/whats-new/`
- The dialog that shows them, and the "seen" bookkeeping in localStorage (`huxflux:whats-new-seen`)
- The `huxflux:open-whats-new` window event that reopens the dialog with recent notes

## Public surface

- `WhatsNewDialog.tsx`: `WhatsNewDialog`, mounted once in the root route; opens itself on load when there are unseen notes
- `releaseNotes.ts`: `releaseNotes`, the note list. Every release adds to it (see the root CLAUDE.md "What's new notes")

## Depends on

- `@huxflux/shared`: `WhatsNewNote`, `selectUnseenNotes`, `sortNewestFirst`
- `@huxflux/ui`: `Modal`, `ModalActions`, `Button`

## Sub-domains

None.

## Quirks

- Notes are tracked by id, not by version, so a note seen in a beta is not shown again when production ships it. A fresh install shows nothing.
- The title shows `VITE_HUXFLUX_VERSION`, injected at build time from the release version (the server package version for the web build, the Tauri config version for desktop). Dev builds show no version.
- Notes count as seen as soon as the dialog opens, not when it closes, so a reload mid-read does not show them again.
