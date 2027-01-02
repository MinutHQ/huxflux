import { LoroDoc, VersionVector, type JsonSchema, type PeerID } from "loro-crdt/base64"

import { fromBase64, toBase64 } from "../src/base64.ts"
import type { Command, News, Person, Report, Unsent } from "../src/index.ts"
import { fill, written } from "./pageFile.ts"

interface Place {
  person: Person
  hear: (command: Command) => void
}

/** Does in the page what the hub does, for trying the editor without one. It saves and checks nothing. */
export class PretendHub {
  private doc = new LoroDoc()
  private places = new Map<string, Place>()
  private last = 0
  private version = 1

  constructor(
    text: string,
    private delay: number,
    private kind: "markdown" | "html" = "markdown",
  ) {
    this.doc.setPeerId("0")
    if (kind === "html") fill(this.doc, text)
    else this.doc.getText("text").insert(0, text)
    this.doc.commit()
  }

  get text(): string {
    return this.kind === "html" ? written(this.doc) : this.doc.getText("text").toString()
  }

  /** What a new editor gets, in bytes. */
  get size(): number {
    return this.doc.export({ mode: "snapshot" }).length
  }

  /** After every change. */
  listen(work: () => void): void {
    this.doc.subscribe(work)
  }

  open(name: string, device: string, query: { editor?: string; has?: string }, hear: (command: Command) => void): string {
    const editor = query.editor ?? String((this.last += 1))
    const known = this.doc.oplogVersion()
    const has = query.has ? VersionVector.decode(fromBase64(query.has)) : undefined
    const changes = toBase64(this.doc.export({ mode: "update", from: has }))
    const person: Person = { editor, by: { person: { name } }, device, cursor: null }
    this.places.set(editor, { person, hear })
    const people = this.peopleFor(editor)
    const data = { document: "doc", editor, kind: this.kind, version: this.version, changes, known: toBase64(known.encode()), people }
    this.soon(() => hear({ type: "open", data }))
    this.tellPeople()
    return editor
  }

  leave(editor: string): void {
    this.places.delete(editor)
    this.tellPeople()
  }

  receive(editor: string, { id, to, body }: Extract<Report, { type: "send" }>): void {
    const place = this.places.get(editor)
    if (!place) return
    // What is said can't change any more, as on a real way.
    const sent = JSON.parse(JSON.stringify(body)) as { changes?: string; cursor?: string | null }
    this.soon(() => {
      if (!this.places.has(editor)) return
      if (to === "changes" && sent.changes) this.change(() => void this.doc.importJsonUpdates(JSON.parse(sent.changes!) as JsonSchema), editor)
      else this.point(place.person, sent.cursor ?? null)
      place.hear({ type: "answer", id })
    })
  }

  /** What an app kept, from an editor that is gone. */
  receiveKept({ changes }: Unsent): void {
    this.change(() => void this.doc.importJsonUpdates(JSON.parse(changes) as JsonSchema))
  }

  private point(person: Person, cursor: string | null): void {
    person.cursor = cursor
    this.tell({ type: "cursor", editor: person.editor, cursor }, person.editor)
  }

  private change(work: () => void, by?: string): void {
    const before = this.doc.oplogVersion()
    work()
    this.tell({ type: "changed", changes: toBase64(this.doc.export({ mode: "update", from: before })) }, by)
  }

  /** An agent reads now and publishes later. What people write meanwhile has to stay. */
  agentWorks(ms: number, change: (doc: LoroDoc) => void, done: () => void): void {
    const agent = this.doc.fork()
    agent.setPeerId(String(1_000_000 + (this.last += 1)) as PeerID)
    const begun = agent.oplogVersion()
    change(agent)
    agent.commit()
    setTimeout(() => {
      this.change(() => void this.doc.import(agent.export({ mode: "update", from: begun })))
      this.version += 1
      this.tell({ type: "saved", version: this.version })
      done()
    }, ms)
  }

  private peopleFor(editor: string): Person[] {
    return [...this.places.values()].filter(({ person }) => person.editor !== editor).map(({ person }) => ({ ...person }))
  }

  private tellPeople(): void {
    for (const [editor, { hear }] of this.places) {
      const people = this.peopleFor(editor)
      this.soon(() => this.places.has(editor) && hear({ type: "news", data: { type: "people", people } }))
    }
  }

  tell(data: News, except?: string): void {
    for (const [editor, { hear }] of this.places) {
      if (editor !== except) this.soon(() => this.places.get(editor)?.hear === hear && hear({ type: "news", data }))
    }
  }

  private soon(work: () => void): void {
    setTimeout(work, this.delay)
  }
}
