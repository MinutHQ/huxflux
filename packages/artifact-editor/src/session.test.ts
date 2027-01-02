import { afterEach, beforeEach, expect, test, vi } from "vitest"

import { PretendHub } from "../pages/pretendHub.ts"
import { fromBase64, toBase64 } from "./base64.ts"
import type { Command, Report } from "./messages.ts"
import { Session } from "./session.ts"

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

/** A window without a screen. */
class Window {
  readonly reports: Report[] = []
  readonly session: Session
  isOn = true
  /** Changes arrive, but the answer doesn't. */
  losesAnswers = false
  private editor: string | null = null

  constructor(private hub: PretendHub) {
    this.session = new Session({
      report: (report) => this.hear(report),
      begin: () => undefined,
      changed: () => undefined,
      peopleChanged: () => undefined,
    })
    this.session.connect()
  }

  private hear(report: Report): void {
    this.reports.push(report)
    if (report.type === "connect" && this.isOn) {
      this.editor = this.hub.open("Ada", "test", report.query, (command) => this.isOn && this.take(command))
    } else if (report.type === "connect") setTimeout(() => this.session.offline())
    else if (report.type === "send" && this.isOn && this.editor) this.hub.receive(this.editor, report)
    else if (report.type === "send") setTimeout(() => this.session.answer(report.id, "no_connection"))
  }

  private take(command: Command): void {
    if (command.type === "open") this.session.open(command.data)
    else if (command.type === "news") this.session.hear(command.data)
    else if (command.type === "answer" && !this.losesAnswers) this.session.answer(command.id, command.code)
  }

  get text(): string {
    return this.session.text.toString()
  }

  types(at: number, text: string): void {
    this.session.text.insert(at, text)
    this.session.commit()
  }

  leave(): void {
    this.isOn = false
    if (this.editor) this.hub.leave(this.editor)
    this.session.offline()
  }

  comeBack(): void {
    this.isOn = true
    this.session.connect()
  }

  get sent(): number {
    return this.reports.filter((report) => report.type === "send" && report.to === "changes").length
  }
}

const settle = () => vi.advanceTimersByTime(60_000)

function two(text: string): { hub: PretendHub; one: Window; other: Window } {
  const hub = new PretendHub(text, 20)
  const windows = { hub, one: new Window(hub), other: new Window(hub) }
  settle()
  return windows
}

test("both see what both write", () => {
  const { hub, one, other } = two("one two")
  one.types(3, " and a half")
  other.types(7, " three")
  settle()
  expect(hub.text).toBe("one and a half two three")
  expect(one.text).toBe(hub.text)
  expect(other.text).toBe(hub.text)
  expect(one.session.unsent).toBe(false)
})

test("what somebody writes while away comes in later, next to what others wrote", () => {
  const { hub, one, other } = two("one two")
  one.leave()
  one.types(0, "zero ")
  other.types(7, " three")
  settle()
  expect(one.session.unsent).toBe(true)
  expect(hub.text).toBe("one two three")
  one.comeBack()
  settle()
  expect(hub.text).toBe("zero one two three")
  expect(one.text).toBe(hub.text)
  expect(other.text).toBe(hub.text)
})

test("a change whose answer was lost isn't there twice", () => {
  const { hub, one } = two("")
  one.losesAnswers = true
  one.types(0, "once")
  vi.advanceTimersByTime(200)
  expect(hub.text).toBe("once")
  expect(one.session.unsent).toBe(true)
  one.losesAnswers = false
  one.leave()
  one.comeBack()
  settle()
  expect(hub.text).toBe("once")
  expect(one.session.unsent).toBe(false)
})

test("fast typing is a few requests", () => {
  const { hub, one } = two("")
  for (let at = 0; at < 100; at += 1) {
    one.types(at, "a")
    vi.advanceTimersByTime(5)
  }
  settle()
  expect(hub.text).toBe("a".repeat(100))
  expect(one.sent).toBeLessThan(15)
})

test("undo takes back only what this window did", () => {
  const { hub, one, other } = two("middle")
  one.types(0, "mine ")
  settle()
  other.types(hub.text.length, " theirs")
  settle()
  expect(one.session.undo()).toBe(true)
  expect(one.session.undo()).toBe(false)
  settle()
  expect(hub.text).toBe("middle theirs")
  expect(one.session.redo()).toBe(true)
  settle()
  expect(other.text).toBe("mine middle theirs")
})

test("words that don't fit into a document that began again are given back", () => {
  const { one } = two("old")
  one.leave()
  one.types(3, " and mine")
  const hub = new PretendHub("new", 0)
  const reports: Report[] = []
  const fresh = new Session({ report: (report) => void reports.push(report), begin: () => undefined, changed: () => undefined, peopleChanged: () => undefined })
  hub.open("Ada", "test", {}, (command) => command.type === "open" && one.session.open({ ...command.data, document: "another" }))
  vi.advanceTimersByTime(10)
  fresh.end()
  expect(one.reports).toContainEqual({ type: "kept", text: "old and mine" })
  expect(one.text).toBe("new")
  expect(one.session.unsent).toBe(false)
})

test("it waits longer and longer for a hub that is away, and not at all if it may not", () => {
  const { one } = two("")
  one.leave()
  const before = one.reports.length
  vi.advanceTimersByTime(60_000)
  const tries = one.reports.slice(before).filter((report) => report.type === "connect").length
  expect(tries).toBeGreaterThan(4)
  expect(tries).toBeLessThan(12)
  one.session.offline("not_allowed")
  const after = one.reports.length
  vi.advanceTimersByTime(60_000)
  expect(one.reports.slice(after)).toEqual([])
  expect(one.reports.at(-1)).toMatchObject({ type: "closed", code: "not_allowed" })
})

test("too much at once goes on after a pause", () => {
  const { hub, one } = two("")
  one.types(0, "text")
  vi.advanceTimersByTime(45)
  const [sent] = one.reports.filter((report) => report.type === "send" && report.to === "changes")
  if (sent?.type !== "send") throw new Error("nothing was sent")
  one.session.answer(sent.id, "too_fast")
  expect(one.sent).toBe(1)
  settle()
  expect(one.sent).toBe(2)
  expect(hub.text).toBe("text")
})

test("bytes come out as they went in", () => {
  const bytes = Uint8Array.from({ length: 70_000 }, (_, at) => at % 256)
  expect(fromBase64(toBase64(bytes))).toEqual(bytes)
})

const keeps = (window: Window) => window.reports.flatMap((report) => (report.type === "keep" ? [report.unsent] : []))

test("the app keeps what couldn't be sent, and forgets it once it has arrived", () => {
  const { hub, one, other } = two("one two")
  one.types(0, "zero ")
  settle()
  expect(keeps(one)).toEqual([])
  one.leave()
  one.types(8, "half ")
  vi.advanceTimersByTime(200)
  one.types(one.text.length, " three\n")
  other.types(0, "minus ")
  vi.advanceTimersByTime(1000)
  const [unsent, ...more] = keeps(one)
  expect(more).toEqual([])
  expect(unsent?.words).toBe("half \n three\n")
  // Without this editor.
  hub.receiveKept(unsent!)
  settle()
  expect(other.text).toBe("minus zero onehalf  two three\n")
  one.comeBack()
  settle()
  expect(one.text).toBe(other.text)
  expect(keeps(one).slice(1)).toEqual([null])
})

test("what is written is kept at once when the editor goes away", () => {
  const { one } = two("")
  one.leave()
  one.types(0, "a")
  one.session.keep()
  one.session.keep()
  expect(keeps(one).map((unsent) => unsent?.words)).toEqual(["a"])
  one.types(1, "b")
  one.session.undo()
  settle()
  expect(keeps(one)).toHaveLength(2)
  one.session.end()
})
