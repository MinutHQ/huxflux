import { LoroDoc, LoroText, UndoManager, VersionVector, type LoroEventBatch, type PeerID } from "loro-crdt/base64"

import { fromBase64, toBase64 } from "./base64.ts"
import { colorOf } from "./people.ts"
import type { News, Opened, Person, Report, Unsent, Version } from "./messages.ts"

/** So that fast typing is a few requests in a second, and nobody notices. */
const COLLECT_MS = 40
const CURSOR_MS = 120
/** So that typing with a connection hardly ever writes to the disk. */
const KEEP_MS = 500
/** After `too_fast`. */
const SLOW_MS = 1500
const FIRST_WAIT_MS = 500
const LONGEST_WAIT_MS = 30_000
/** The origin of what the user does, as opposed to undoing it. */
export const TYPED = "typed"

const AGAIN = new Set(["no_connection", "internal", "not_open", "changes_missing", "limited"])

export interface SessionHost {
  report(report: Report): void
  /** There is another document now, such as at the start. */
  begin(session: Session): void
  /** Somebody else changed something, or the user took something back. */
  changed(event: LoroEventBatch, agent: string | null): void
  peopleChanged(people: Person[]): void
}

/** The document, and what goes to the hub and comes from there. Knows nothing of a screen. */
export class Session {
  doc = new LoroDoc()
  undoManager: UndoManager | null = null
  people: Person[] = []
  version: Version = ""
  /** The colour of the agent whose change is being put in right now. */
  private arriving: string | null = null
  connected = false
  private opened: Opened | null = null
  /** What of the user's own changes the hub has. */
  private known = 0
  private sending: { id: number; end: number } | null = null
  /** How much of it the app has kept, if anything. */
  private kept: number | null = null
  private sentCursor: string | null = null
  private cursor: string | null = null
  private lastId = 0
  private failures = 0
  private slowUntil = 0
  private timers = new Map<string, ReturnType<typeof setTimeout>>()
  private stopListening: (() => void) | null = null

  constructor(private host: SessionHost) {}

  get text(): LoroText {
    return this.doc.getText("text")
  }

  get kind(): string {
    return this.opened?.kind ?? "markdown"
  }

  get isOpen(): boolean {
    return this.opened !== null
  }

  get peer(): PeerID {
    return this.doc.peerIdStr
  }

  private get own(): number {
    return this.doc.oplogVersion().get(this.peer) ?? 0
  }

  get unsent(): boolean {
    return this.isOpen && this.own > this.known
  }

  connect(): void {
    const before = this.opened
    const query = before
      ? { document: before.document, editor: before.editor, has: toBase64(this.doc.oplogVersion().encode()) }
      : {}
    this.host.report({ type: "connect", query })
  }

  open(opened: Opened): void {
    const isSame = this.opened?.document === opened.document && this.opened.editor === opened.editor
    if (!isSame) this.beginAgain(opened)
    this.opened = opened
    this.doc.import(fromBase64(opened.changes))
    this.known = VersionVector.decode(fromBase64(opened.known)).get(this.peer) ?? 0
    this.sending = null
    this.sentCursor = null
    this.failures = 0
    this.forget("connect")
    this.connected = true
    this.version = opened.version
    if (!isSame) this.host.begin(this)
    this.setPeople(opened.people)
    this.flush()
    this.keepLater()
    this.sendCursor()
  }

  /** What of the user is lost with the document. A page is more than its words, so there these are only the new ones. */
  private words(): string {
    if (this.kind === "markdown") return this.text.toString()
    return this.notSent()?.words ?? ""
  }

  /** Words that the hub never got can't be merged into another document, so the user gets them back. */
  private beginAgain(opened: Opened): void {
    if (this.unsent) this.host.report({ type: "kept", text: this.words() })
    this.kept = null
    this.stopListening?.()
    this.doc = new LoroDoc()
    this.undoManager = null
    this.stopListening = this.doc.subscribe((event) => {
      if (event.by !== "local" || event.origin !== TYPED) this.host.changed(event, this.arriving)
    })
    this.doc.setPeerId(opened.editor as PeerID)
    this.undoManager = new UndoManager(this.doc, { mergeInterval: 600, maxUndoSteps: 500 })
  }

  hear(news: News): void {
    if (news.type === "changed") {
      this.arriving = news.agent === undefined ? null : colorOf(news.editor ?? "")
      this.doc.import(fromBase64(news.changes))
      this.arriving = null
    } else if (news.type === "people") this.setPeople(news.people)
    else if (news.type === "saved") this.version = news.version
    else if (news.type === "cursor") {
      const moved = (one: Person) => (one.editor === news.editor ? { ...one, cursor: news.cursor } : one)
      this.setPeople(this.people.map(moved))
    } else if (news.type === "closed") this.close(news)
    this.tell()
  }

  private close({ code, message, again }: { code: string; message: string; again: boolean }): void {
    this.connected = false
    this.setPeople([])
    if (again) this.connect()
    else this.host.report({ type: "closed", code, message })
  }

  /** The connection is gone. What the user writes meanwhile is sent later. */
  offline(code = "no_connection"): void {
    this.connected = false
    this.sending = null
    this.setPeople([])
    this.forget("connect")
    if (!AGAIN.has(code)) {
      this.host.report({ type: "closed", code, message: "This document can't be edited." })
      return
    }
    const wait = Math.min(FIRST_WAIT_MS * 2 ** this.failures, LONGEST_WAIT_MS)
    this.failures += 1
    // Apps that all lost the same hub don't come back at the same moment.
    this.later("connect", wait * (0.75 + Math.random() / 2), () => this.connect())
  }

  /** What the user did is in the document. */
  commit(): void {
    this.doc.commit({ origin: TYPED })
    this.changedHere()
  }

  changedHere(): void {
    if (!this.timers.has("flush")) this.later("flush", COLLECT_MS, () => this.flush())
    this.keepLater()
    this.tell()
  }

  private keepLater(): void {
    if (!this.unsent) this.keep()
    else if (!this.timers.has("keep")) this.later("keep", KEEP_MS, () => this.keep())
  }

  /** Gives the app what it has to keep. Call it before the editor goes away. */
  keep(): void {
    this.forget("keep")
    const end = this.unsent ? this.own : null
    if (end === this.kept) return
    this.kept = end
    this.host.report({ type: "keep", unsent: this.notSent() })
  }

  /** The document as the hub knows it, as far as this editor can tell. */
  private get arrived(): VersionVector {
    const version = this.doc.oplogVersion()
    version.setEnd({ peer: this.peer, counter: this.known })
    return version
  }

  private notSent(): Unsent | null {
    if (!this.opened || !this.unsent) return null
    const { document, editor } = this.opened
    const words: string[] = []
    for (const [, change] of this.doc.diff(this.doc.vvToFrontiers(this.arrived), this.doc.oplogFrontiers())) {
      if (change.type !== "text") continue
      for (const part of change.diff) if (part.insert) words.push(part.insert)
    }
    return { document, editor, changes: this.changesSince(this.arrived), words: words.join("\n") }
  }

  private changesSince(version: VersionVector): string {
    return JSON.stringify(this.doc.exportJsonUpdates(version, undefined, false))
  }

  undo(): boolean {
    return this.step((manager) => manager.undo())
  }

  redo(): boolean {
    return this.step((manager) => manager.redo())
  }

  private step(go: (manager: UndoManager) => boolean): boolean {
    const done = this.undoManager !== null && go(this.undoManager)
    if (done) this.changedHere()
    return done
  }

  private flush(): void {
    if (!this.connected || !this.opened || this.sending || !this.unsent) return
    const now = Date.now()
    if (now < this.slowUntil) return this.later("flush", this.slowUntil - now, () => this.flush())
    const end = this.own
    const changes = this.changesSince(this.arrived)
    this.sending = { id: (this.lastId += 1), end }
    const { document, editor } = this.opened
    this.host.report({ type: "send", id: this.sending.id, to: "changes", body: { document, editor, changes } })
  }

  answer(id: number, code?: string): void {
    if (this.sending?.id !== id) return
    const { end } = this.sending
    this.sending = null
    if (!code) this.known = Math.max(this.known, end)
    else if (code === "too_fast") this.slowUntil = Date.now() + SLOW_MS
    else return this.refused(code)
    this.changedHere()
  }

  private refused(code: string): void {
    // The stream may not have noticed yet.
    if (code === "no_connection") return this.offline()
    if (code === "internal") {
      this.later("flush", SLOW_MS, () => this.flush())
      this.slowUntil = Date.now() + SLOW_MS
      return
    }
    if (AGAIN.has(code)) return this.connect()
    this.close({ code, message: "The last change can't be saved.", again: false })
  }

  /** Where the user is, for the others. */
  point(cursor: string | null): void {
    this.cursor = cursor
    if (!this.timers.has("cursor")) this.later("cursor", CURSOR_MS, () => this.sendCursor())
  }

  private sendCursor(): void {
    if (!this.connected || !this.opened || this.cursor === this.sentCursor) return
    this.sentCursor = this.cursor
    const { document, editor } = this.opened
    const body = { document, editor, cursor: this.cursor }
    this.host.report({ type: "send", id: (this.lastId += 1), to: "cursor", body })
  }

  private setPeople(people: Person[]): void {
    this.people = people
    this.host.peopleChanged(people)
  }

  private later(name: string, ms: number, work: () => void): void {
    this.forget(name)
    const timer = setTimeout(() => {
      this.timers.delete(name)
      work()
    }, ms)
    this.timers.set(name, timer)
  }

  private forget(name: string): void {
    clearTimeout(this.timers.get(name))
    this.timers.delete(name)
  }

  /** Set by whoever shows the state. */
  tell: () => void = () => undefined

  end(): void {
    for (const timer of this.timers.values()) clearTimeout(timer)
    this.stopListening?.()
  }
}
