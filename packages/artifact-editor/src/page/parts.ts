import { LoroText, type LoroDoc, type LoroMap, type LoroTree, type TreeID } from "loro-crdt/base64"

import { endsItself } from "./fits.ts"
import type { Edit } from "./plan.ts"
import { isVoid, nameOf, renamed, without } from "./source.ts"

/** What a part of the page consists of. The names are those of `crates/documents`. */
export interface Part {
  before: string
  open: string
  close: string
  fixed: string | null
  text: LoroText | null
  attributes: Map<string, string | null>
  styles: Map<string, string | null>
}

export type Place = { parent: TreeID | undefined; index: number }

/** To make a part that wasn't there. */
export interface NewPart {
  before?: string | undefined
  open?: string | undefined
  close?: string | undefined
  fixed?: string | undefined
  words?: string | undefined
}

const KEYS = { before: "b", open: "o", close: "c", fixed: "x" } as const
const WORDS = "t"

/** The page as a tree, in which others move and change parts at the same time. */
export class Parts {
  readonly tree: LoroTree

  constructor(private doc: LoroDoc) {
    this.tree = doc.getTree("page")
    this.tree.enableFractionalIndex(0)
  }

  /** What is before the first part, and after the last one. */
  around(name: "head" | "tail"): string {
    const words = this.doc.getMap("around").get(name)
    return typeof words === "string" ? words : ""
  }

  children(parent: TreeID | undefined): TreeID[] {
    const nodes = parent ? this.tree.getNodeByID(parent)?.children() : this.tree.roots()
    return (nodes ?? []).map((node) => node.id)
  }

  isThere(id: TreeID): boolean {
    return this.tree.has(id) && !this.tree.isNodeDeleted(id)
  }

  parent(id: TreeID): TreeID | undefined {
    return this.tree.getNodeByID(id)?.parent()?.id
  }

  place(id: TreeID): Place {
    return { parent: this.parent(id), index: this.tree.getNodeByID(id)?.index() ?? 0 }
  }

  private about(id: TreeID): LoroMap {
    return this.tree.getNodeByID(id)!.data
  }

  now(id: TreeID): Part {
    const part: Part = { before: "", open: "", close: "", fixed: null, text: null, attributes: new Map(), styles: new Map() }
    const about = this.about(id)
    for (const key of about.keys()) {
      const value = about.get(key)
      if (key === WORDS) part.text = value as LoroText
      else if (typeof value !== "string" && value !== false) continue
      else if (key.startsWith("a:")) part.attributes.set(key.slice(2), value || (value === "" ? "" : null))
      else if (key.startsWith("s:")) part.styles.set(key.slice(2), value || null)
      else if (typeof value !== "string") continue
      else if (key === KEYS.before) part.before = value
      else if (key === KEYS.open) part.open = value
      else if (key === KEYS.close) part.close = value
      else if (key === KEYS.fixed) part.fixed = value
    }
    return part
  }

  create({ parent, index }: Place, given: NewPart): TreeID {
    const node = this.tree.createNode(parent, index)
    for (const key of ["before", "open", "close", "fixed"] as const) {
      const value = given[key]
      if (value) node.data.set(KEYS[key], value)
    }
    if (given.words !== undefined) this.write(node.id, given.words)
    return node.id
  }

  private write(id: TreeID, words: string): void {
    const text = this.about(id).setContainer(WORDS, new LoroText())
    if (words !== "") text.insert(0, words)
  }

  edit(text: LoroText, edits: Edit[]): void {
    for (const { from, to, insert } of edits.toReversed()) {
      if (to > from) text.delete(from, to - from)
      if (insert !== "") text.insert(from, insert)
    }
  }

  setAttribute(id: TreeID, name: string, value: string | null): void {
    this.about(id).set(`a:${name}`, value ?? false)
  }

  setStyle(id: TreeID, name: string, value: string | null): void {
    this.about(id).set(`s:${name}`, value ?? false)
  }

  /** Makes another element of it, such as a heading of a paragraph. */
  rename(id: TreeID, name: string): void {
    const { open, close } = this.now(id)
    this.about(id).set(KEYS.open, renamed(open, name))
    this.about(id).set(KEYS.close, close.includes("</") ? renamed(close, name) : `${close}</${name}>`)
  }

  close(id: TreeID, source: string): void {
    this.about(id).set(KEYS.close, source)
  }

  remove(id: TreeID): void {
    const { parent, index } = this.place(id)
    this.tree.delete(id)
    this.end(this.children(parent)[index - 1])
  }

  /** Without an end tag, an element would take in what comes after it in another place. */
  end(id: TreeID | undefined): void {
    if (!id) return
    const { open, close } = this.now(id)
    const name = nameOf(open)
    if (name === "" || isVoid(name) || close.includes("</")) return
    const { parent, index } = this.place(id)
    const next = this.children(parent)[index + 1]
    if (next && !endsItself(name, nameOf(this.now(next).open))) this.about(id).set(KEYS.close, `${close}</${name}>`)
  }

  move(id: TreeID, { parent, index }: Place): void {
    const from = this.place(id)
    const before = this.children(from.parent)[from.index - 1]
    const isLater = from.parent === parent && from.index < index
    this.tree.move(id, parent, isLater ? index - 1 : index)
    for (const one of [before, this.children(parent)[this.place(id).index - 1], id]) this.end(one)
  }

  /** The same again with everything in it, right after it. Names that a page can have only once aren't copied. */
  duplicate(id: TreeID): TreeID {
    const { parent, index } = this.place(id)
    const made = this.copy(id, { parent, index: index + 1 })
    for (const one of [id, made]) this.end(one)
    return made
  }

  private copy(id: TreeID, place: Place): TreeID {
    const now = this.now(id)
    const words = now.text?.toString()
    const made = this.create(place, { ...now, open: without(now.open, "id"), fixed: now.fixed ?? undefined, words })
    for (const [name, value] of now.attributes) this.setAttribute(made, name, value)
    for (const [name, value] of now.styles) this.setStyle(made, name, value)
    this.children(id).forEach((child, index) => this.copy(child, { parent: made, index }))
    return made
  }

  /** Another one like it, for what comes after the cursor. */
  like(id: TreeID, place: Place, words: string, name?: string): TreeID {
    const { before, open, styles } = this.now(id)
    const line = /\n[ \t]*$/.exec(before)?.[0] ?? ""
    const own = name ? `<${name}>` : without(open, "id")
    const made = this.create(place, { before: line, open: own, close: `</${nameOf(own)}>`, words })
    if (!name) for (const [style, value] of styles) this.setStyle(made, style, value)
    return made
  }
}
