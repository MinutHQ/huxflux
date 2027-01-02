import type { Manifest } from "@common-artifacts/sdk/format"
import type { Caller } from "@common-artifacts/sdk/server"

import { Journal, whoIs, type Kept, type Who } from "./keeping.ts"
import { Allowance, LONGEST_CURSOR, MOST_PEOPLE, type Timing } from "./limits.ts"
import { newPeer, SharedDocument, toBase64 } from "./merging.ts"
import { EditingError, notOpen, type Editor, type News, type Opened, type Opening } from "./messages.ts"

/** A version whose main file people edit. */
export interface Text {
  version: string
  manifest: Manifest
  kind: "markdown" | "html"
  source: string
}

interface Present<Context> {
  caller: Caller<Context>
  shown: Editor
  allowance: Allowance
  hear(news: News): void
}

const isSamePerson = (one: Who, other: Who) =>
  one.person.id === other.person.id && one.actingAs === other.actingAs

/** One document that is open, and everybody in it. Nothing here waits. */
export class Room<Context = unknown> {
  readonly id: string
  readonly journal: Journal
  /** The version that the document includes. */
  base: Text
  /** Who changed something last. The next version is by them. */
  writer: Caller<Context> | null = null
  /** When the first change was that isn't in a version, and the last one. */
  changed: { since: number; last: number } | null = null
  usedAt: number
  /** Asks for no version before, after one couldn't be saved. */
  notBefore = 0
  #leftAt: number | null = null
  #document: SharedDocument
  /** To begin again from, if a change leaves the document harmed. */
  #kept: { start: Uint8Array; changes: Uint8Array[] }
  readonly #editors: Map<string, Who> = new Map()
  readonly #people = new Map<string, Present<Context>>()
  /** Agents at work, and when they made their last step. */
  readonly #working = new Map<string, number>()

  constructor(base: Text, now: number, journal = new Journal(null, ""), kept: Kept | null = null) {
    this.base = base
    this.usedAt = now
    this.journal = journal
    this.id = kept?.id ?? crypto.randomUUID()
    if (kept) {
      this.#document = SharedDocument.open(kept.kind, kept.start, kept.changes, newPeer())
      this.#kept = { start: kept.start, changes: kept.changes }
      this.#editors = new Map(kept.editors)
      this.changed = kept.changed
    } else {
      this.#document = SharedDocument.begin(base.kind, base.source, newPeer())
      this.#kept = { start: this.#document.everything(), changes: [] }
      this.keep()
    }
  }

  /** Writes the document anew, as it is now. */
  keep(): void {
    const { kind, version, source } = this.base
    const basis = { version, source, changed: this.changed, writer: this.writer && whoIs(this.writer) }
    const start = this.#document.toKeep()
    // Otherwise it goes on from the older start, which can be opened.
    if (!start) return this.journal.add({ type: "basis", ...basis })
    this.journal.begin({ type: "document", format: 1, id: this.id, kind, at: this.usedAt, editors: [...this.#editors], ...basis }, start)
  }

  get people(): Present<Context>[] {
    return [...this.#people.values()]
  }

  written(): string {
    return this.#document.written()
  }

  /** Runs `work`, and goes back to how it was before if that harmed the document. */
  #change(now: number, work: (document: SharedDocument) => Uint8Array, writer = this.writer): Uint8Array {
    try {
      const change = work(this.#document)
      if (change.length === 0) return change
      this.#kept.changes.push(change)
      this.changed = { since: this.changed?.since ?? now, last: now }
      this.writer = writer
      this.journal.add({ type: "change", at: now, writer: writer && whoIs(writer) }, change)
      if (this.#kept.changes.length > 500) {
        this.#kept = { start: this.#document.everything(), changes: [] }
        this.keep()
      }
      return change
    } catch (error) {
      if (this.#document.isHarmed()) {
        this.#document.free()
        this.#document = SharedDocument.open(this.base.kind, this.#kept.start, this.#kept.changes, newPeer())
      }
      throw error
    }
  }

  enter(caller: Caller<Context>, opening: Opening, device: string, hear: (news: News) => void, now: number): Opened {
    const known = opening.editor === undefined ? undefined : this.#editors.get(opening.editor)
    const goesOn = opening.document === this.id && known !== undefined && isSamePerson(known, caller)
    const editor = goesOn ? opening.editor! : newPeer()
    const changes = goesOn && opening.has ? this.#document.since(opening.has) : this.#document.everything()
    // The connection that it had before may not have noticed yet that it is lost.
    this.end(editor, { type: "closed", code: "replaced", message: "This editor is connected again.", again: false }, now)
    if (this.#people.size >= MOST_PEOPLE) throw new EditingError("too_many_editors", "Too many have this document open.", 429)
    const people = this.people.map((one) => one.shown)
    const by = { person: { name: caller.person.name }, ...(caller.actingAs === "agent" && { agent: { name: caller.agent.name } }) }
    if (!goesOn) {
      this.#editors.set(editor, whoIs(caller))
      this.journal.add({ type: "editor", editor, who: whoIs(caller) })
    }
    this.#people.set(editor, { caller, hear, shown: { editor, by, device, cursor: null }, allowance: new Allowance(now) })
    this.#leftAt = null
    this.usedAt = now
    this.#tellPeople(editor)
    const { kind, version } = this.base
    return { document: this.id, editor, kind, version, people, changes: toBase64(changes), known: toBase64(this.#document.version()) }
  }

  /** Checks that this editor is here and may send this much now. */
  #present(caller: Caller<Context>, editor: string, bytes: number, now: number): Present<Context> {
    const present = this.#people.get(editor)
    if (!present || !isSamePerson(present.caller, caller)) throw notOpen()
    if (!present.allowance.take(bytes, now)) throw new EditingError("too_fast", "Wait a moment before you send more.", 429)
    this.usedAt = now
    return present
  }

  receive(caller: Caller<Context>, editor: string, changes: string, now: number): void {
    this.#present(caller, editor, changes.length, now)
    const passedOn = this.#change(now, (document) => document.receive(changes, editor), caller)
    if (passedOn.length === 0) return
    this.#pass(passedOn, caller, editor)
  }

  point(caller: Caller<Context>, editor: string, cursor: string | null, now: number): void {
    if (cursor !== null && cursor.length > LONGEST_CURSOR) throw new EditingError("too_large", "A cursor is shorter.", 400)
    this.#present(caller, editor, 0, now).shown.cursor = cursor
    this.tell({ type: "cursor", editor, cursor }, editor)
  }

  /** Puts in what somebody changed from `base` to `next`, whatever people did since. */
  merge(base: string, next: string, caller: Caller<Context>, now: number): void {
    const changes = this.#change(now, (document) => document.merge(base, next))
    if (changes.length > 0) this.#pass(changes, caller)
  }

  #pass(changes: Uint8Array, by: Caller<Context>, editor?: string): void {
    const agent = by.actingAs === "agent" && { agent: by.agent.name }
    const news: News = { type: "changed", changes: toBase64(changes), ...agent, ...(editor !== undefined && { editor }) }
    this.journal.then(() => this.tell(news, editor))
  }

  /** One step of an agent that works in here without an editor. Everybody sees what it did, and where. */
  step(caller: Caller<Context>, editor: string, change: (now: string) => { base: string; next: string }, now: number): void {
    const present = this.#present(caller, editor, 0, now)
    this.#working.set(editor, now)
    const before = this.#document.version()
    const { base, next } = change(this.written())
    const changes = this.#change(now, (document) => document.merge(base, next), caller)
    if (changes.length === 0) return
    const cursor = this.#document.placeSince(before) ?? null
    present.shown.cursor = cursor
    this.#pass(changes, caller, editor)
    this.journal.then(() => this.tell({ type: "cursor", editor, cursor }, editor))
  }

  /** `seen` is `changed` from when the version was made. Whatever came later isn't in it. */
  saved(base: Text, seen: Room["changed"]): void {
    this.base = base
    this.changed = this.changed && seen && this.changed.last > seen.last ? { since: seen.last, last: this.changed.last } : null
    this.keep()
    this.journal.then(() => this.tell({ type: "saved", version: base.version }))
  }

  /** Whether an agent is in the middle of something that becomes one version. */
  get isWorkedOn(): boolean {
    return this.#working.size > 0
  }

  /** From now on, this editor is an agent at work. */
  works(editor: string, now: number): void {
    this.#working.set(editor, now)
  }

  endIdle(idleMs: number, now: number): void {
    const message = "The agent did nothing for a long time."
    for (const [editor, at] of [...this.#working]) {
      if (now - at >= idleMs) this.end(editor, { type: "closed", code: "not_open", message, again: false }, now)
    }
  }

  isDue({ pauseMs, longestMs, goneMs }: Timing, now: number): boolean {
    if (!this.changed || now < this.notBefore) return false
    if (this.isWorkedOn) return now - this.changed.since >= longestMs
    const hasLeft = this.#leftAt !== null && now - this.#leftAt >= goneMs
    return hasLeft || now - this.changed.last >= pauseMs || now - this.changed.since >= longestMs
  }

  tell(news: News, except?: string): void {
    for (const [editor, { hear }] of this.#people) if (editor !== except) hear(news)
  }

  #tellPeople(except?: string): void {
    // Everybody gets the others, and not themselves.
    for (const [editor, { hear }] of this.#people) {
      if (editor === except) continue
      hear({ type: "people", people: this.people.map((one) => one.shown).filter((one) => one.editor !== editor) })
    }
  }

  /** With `news`, the editor is told why. `hear` leaves only if that connection is still the one of the editor. */
  end(editor: string, news: News | null, now: number, hear?: (news: News) => void): void {
    const present = this.#people.get(editor)
    if (!present || (hear && present.hear !== hear)) return
    this.#people.delete(editor)
    this.#working.delete(editor)
    if (news) present.hear(news)
    if (this.#people.size === 0) this.#leftAt = now
    this.#tellPeople()
  }

  close(news: News, now: number): void {
    for (const editor of this.#people.keys()) this.end(editor, news, now)
  }

  free(): void {
    this.#document.free()
  }
}
