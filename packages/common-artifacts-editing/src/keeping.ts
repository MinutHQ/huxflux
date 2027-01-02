import type { Caller } from "@common-artifacts/sdk/server"

import type { Text } from "./room.ts"

/**
 * Where live documents are kept, so that a restart or a crash loses nothing. It is a list of entries for each artifact,
 * and the SDK alone knows what is in them. One table is enough: `artifact`, a number that counts up, and `entry`.
 */
export interface DocumentStore {
  /** Everything of this artifact, in the order in which it was added. Empty if there is nothing. */
  load(artifact: string): Promise<Uint8Array[]>
  /** Adds all of them at the end, or none. They must be safe on the disk before this returns. */
  append(artifact: string, entries: Uint8Array[]): Promise<void>
  /** Removes everything of this artifact and adds this one, in one step. */
  replace(artifact: string, entry: Uint8Array): Promise<void>
  remove(artifact: string): Promise<void>
  /** The artifacts that have entries. */
  list(): Promise<string[]>
}

/** Somebody without your `context`, because only you know if it can be saved. */
export type Who = Omit<Caller<never>, "context"> & Pick<Caller, "person" | "actingAs">

export type Changed = { since: number; last: number } | null

/** What a version has to be compared with, and what isn't in one yet. */
export interface Basis {
  version: string
  source: string
  changed: Changed
  writer: Who | null
}

type Entry =
  | ({ type: "document"; format: 1; id: string; kind: Text["kind"]; at: number; editors: [string, Who][] } & Basis)
  | ({ type: "basis" } & Basis)
  | { type: "change"; at: number; writer: Who | null }
  | { type: "editor"; editor: string; who: Who }

/** A document as it was kept. */
export interface Kept extends Basis {
  id: string
  kind: Text["kind"]
  /** When something last happened. */
  at: number
  start: Uint8Array
  changes: Uint8Array[]
  editors: Map<string, Who>
}

export function whoIs(caller: Who): Who {
  const { context: _context, ...who } = caller as Caller
  return who as Who
}

/** The length of the JSON, the JSON, and then the content. */
export function pack(entry: Entry, content: Uint8Array = new Uint8Array()): Uint8Array {
  const words = new TextEncoder().encode(JSON.stringify(entry))
  const packed = new Uint8Array(4 + words.length + content.length)
  new DataView(packed.buffer).setUint32(0, words.length)
  packed.set(words, 4)
  packed.set(content, 4 + words.length)
  return packed
}

function unpack(packed: Uint8Array): { entry: Entry; content: Uint8Array } {
  const length = new DataView(packed.buffer, packed.byteOffset, packed.byteLength).getUint32(0)
  const words = new TextDecoder().decode(packed.subarray(4, 4 + length))
  return { entry: JSON.parse(words) as Entry, content: packed.slice(4 + length) }
}

/** `null` if nothing is kept. */
export function readKept(entries: Uint8Array[]): Kept | null {
  const [first, ...later] = entries
  if (!first) return null
  const { entry: head, content: start } = unpack(first)
  if (head.type !== "document" || head.format !== 1) throw new Error("What is kept of this document was written by another version.")
  const kept: Kept = { ...head, start, changes: [], editors: new Map(head.editors) }
  for (const { entry, content } of later.map(unpack)) {
    if (entry.type === "editor") kept.editors.set(entry.editor, entry.who)
    else if (entry.type === "basis") Object.assign(kept, { version: entry.version, source: entry.source, changed: entry.changed, writer: entry.writer })
    else if (entry.type === "change") {
      kept.changes.push(content)
      kept.writer = entry.writer
      kept.at = entry.at
      kept.changed = { since: kept.changed?.since ?? entry.at, last: entry.at }
    }
  }
  return kept
}

/** Writes what happens in one document, in order. What others hear of it waits until it is written. */
export class Journal {
  readonly #store: DocumentStore | null
  readonly #artifact: string
  #first: Uint8Array | null = null
  #later: Uint8Array[] = []
  #hearing: (() => void)[] = []
  #last: Promise<void> = Promise.resolve()

  constructor(store: DocumentStore | null, artifact: string) {
    this.#store = store
    this.#artifact = artifact
  }

  get isBehind(): boolean {
    return this.#first !== null || this.#later.length > 0 || this.#hearing.length > 0
  }

  add(entry: Entry, content?: Uint8Array): void {
    if (this.#store) this.#later.push(pack(entry, content))
  }

  /** Everything before it isn't needed any more. */
  begin(entry: Entry, start: Uint8Array): void {
    if (!this.#store) return
    this.#first = pack(entry, start)
    this.#later = []
  }

  /** Does `work` once everything until now is written. */
  then(work: () => void): void {
    if (this.#store) this.#hearing.push(work)
    else work()
  }

  /** After a failure, the next call tries the same again. */
  flush(): Promise<void> {
    if (!this.#store) return this.#last
    const store = this.#store
    const done = this.#last.catch(() => undefined).then(() => this.#write(store))
    this.#last = done
    done.catch(() => undefined)
    return done
  }

  async #write(store: DocumentStore): Promise<void> {
    const [first, later, count, hearing] = [this.#first, this.#later, this.#later.length, this.#hearing.length]
    if (first) {
      await store.replace(this.#artifact, first)
      if (this.#first === first) this.#first = null
    }
    if (count > 0) {
      await store.append(this.#artifact, later.slice(0, count))
      later.splice(0, count)
    }
    for (const work of this.#hearing.splice(0, hearing)) work()
  }

  async remove(): Promise<void> {
    await this.#last.catch(() => undefined)
    await this.#store?.remove(this.#artifact)
  }
}

/** For tests, and for trying it. It is gone with the process. */
export class MemoryDocuments implements DocumentStore {
  readonly #entries = new Map<string, Uint8Array[]>()

  async load(artifact: string) {
    return [...(this.#entries.get(artifact) ?? [])]
  }

  async append(artifact: string, entries: Uint8Array[]) {
    this.#entries.set(artifact, [...(this.#entries.get(artifact) ?? []), ...entries])
  }

  async replace(artifact: string, entry: Uint8Array) {
    this.#entries.set(artifact, [entry])
  }

  async remove(artifact: string) {
    this.#entries.delete(artifact)
  }

  async list() {
    return [...this.#entries.keys()]
  }
}
