import type { WhatsNewNote } from "@huxflux/shared"

/**
 * Every user-facing change announced in the What's new dialog.
 *
 * Add a note for each feature or visible fix in the same change that ships it,
 * newest at the top. Rules (see the root CLAUDE.md "What's new notes"):
 * - `id` is a unique, stable slug. Never rename or reuse one.
 * - Changes to the UI get a screenshot in `apps/web/public/whats-new/<id>.png`,
 *   referenced as `/whats-new/<id>.png`. Others get a short `body` only.
 * - Write for users, not developers: no file names, no code.
 */
export const releaseNotes: WhatsNewNote[] = [
  {
    id: "whats-new-dialog",
    date: "2026-12-14",
    title: "See what's new after an update",
    body: "After Huxflux updates, this window lists what changed since you last used it, with screenshots when the look of the app changed. Open it again any time from the help menu.",
    screenshot: { src: "/whats-new/whats-new-dialog.png", alt: "The What's new window listing recent changes" },
  },
]
