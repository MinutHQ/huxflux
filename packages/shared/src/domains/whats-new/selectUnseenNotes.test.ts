import { describe, expect, it } from "vitest"
import { selectUnseenNotes, sortNewestFirst } from "./selectUnseenNotes.js"
import type { WhatsNewNote } from "./whats-new.types.js"

function note(id: string, date: string): WhatsNewNote {
  return { id, date, title: id, body: `${id} body` }
}

const notes = [note("a", "2026-12-01"), note("b", "2026-12-10"), note("c", "2026-12-10")]

describe("selectUnseenNotes", () => {
  it("shows nothing on a fresh install and marks every note as seen", () => {
    expect(selectUnseenNotes(notes, null)).toEqual({ unseen: [], seenIds: ["a", "b", "c"] })
  })

  it("shows only notes that were not seen before, newest first", () => {
    const result = selectUnseenNotes(notes, ["a"])
    expect(result.unseen.map((n) => n.id)).toEqual(["b", "c"])
    expect(result.seenIds).toEqual(["a", "b", "c"])
  })

  it("shows nothing when every note was seen", () => {
    expect(selectUnseenNotes(notes, ["a", "b", "c"]).unseen).toEqual([])
  })

  it("treats an empty stored list as an update, not a fresh install", () => {
    expect(selectUnseenNotes(notes, []).unseen.map((n) => n.id)).toEqual(["b", "c", "a"])
  })

  it("keeps ids from notes that no longer exist in this build", () => {
    expect(selectUnseenNotes(notes, ["old", "a"]).seenIds).toEqual(["old", "a", "b", "c"])
  })
})

describe("sortNewestFirst", () => {
  it("orders by date descending and keeps listed order on ties", () => {
    const sorted = sortNewestFirst([note("x", "2026-01-01"), note("y", "2026-02-01"), note("z", "2026-02-01")])
    expect(sorted.map((n) => n.id)).toEqual(["y", "z", "x"])
  })
})
