import type { TreeID } from "loro-crdt/base64"

import { copied, dress, made, setAttribute, type Load } from "./copy.ts"
import { Leaf } from "./leaf.ts"
import type { Part, Parts } from "./parts.ts"
import { nameOf } from "./source.ts"

/** What the screen has of a part. Something like a script has no element. */
export interface Shown {
  id: TreeID
  element: HTMLElement | null
  /** For everything that is text. */
  leaf: Leaf | null
  name: string
  isFixed: boolean
}

/** Deeper than any page that somebody made. Whoever nests parts endlessly would stop the editor of everybody. */
const DEEPEST = 400

/** The page on the screen. It follows the document, and never changes it. */
export class Screen {
  private shown = new Map<TreeID, Shown>()
  private ids = new WeakMap<Node, TreeID>()
  /** Of texts, by the name that Loro gives each. */
  private texts = new Map<string, TreeID>()
  isLocked = false

  constructor(
    readonly page: Document,
    private parts: Parts,
    private load: Load,
  ) {}

  all(): void {
    this.shown.clear()
    this.texts.clear()
    const elements = this.make(undefined, 0)
    this.page.body.replaceChildren(...elements)
    this.write(Array.from(this.shown.values()))
  }

  get(id: TreeID): Shown | undefined {
    return this.shown.get(id)
  }

  idOfText(container: string): TreeID | undefined {
    return this.texts.get(container)
  }

  /** The part that an element belongs to. */
  find(node: Node | null): Shown | null {
    for (let one = node; one; one = one.parentNode) {
      const id = this.ids.get(one)
      if (id) return this.shown.get(id) ?? null
    }
    return null
  }

  get leaves(): Leaf[] {
    return Array.from(this.shown.values()).flatMap(({ leaf }) => leaf ?? [])
  }

  private make(parent: TreeID | undefined, depth: number): HTMLElement[] {
    if (depth > DEEPEST) return []
    return this.parts.children(parent).flatMap((id) => this.one(id, depth) ?? [])
  }

  private one(id: TreeID, depth = 0): HTMLElement | null {
    const now = this.parts.now(id)
    const name = nameOf(now.open)
    const shown: Shown = { id, element: null, leaf: null, name, isFixed: now.fixed !== null }
    this.shown.set(id, shown)
    if (now.fixed !== null) {
      const nodes = copied(this.page, now.fixed, this.load).filter((node) => node.nodeType === Node.ELEMENT_NODE)
      if (nodes.length === 0) return null
      shown.element = nodes[0] as HTMLElement
      shown.name = shown.element.localName
    } else {
      shown.element = made(this.page, now.open || "<x-words>", name || "x-words", this.load)
      this.style(shown.element, now)
      if (now.text) {
        shown.leaf = new Leaf(shown.element, this.load)
        shown.leaf.source = now.text.toString()
        shown.element.contentEditable = String(!this.isLocked)
        this.texts.set(now.text.id, id)
      } else shown.element.append(...this.make(id, depth + 1))
    }
    this.ids.set(shown.element, id)
    return shown.element
  }

  private style(element: HTMLElement, { attributes, styles }: Part): void {
    for (const [name, value] of attributes) {
      if (value === null) element.removeAttribute(name)
      else setAttribute(element, name, value, this.load)
    }
    for (const [name, value] of styles) {
      if (value === null) element.style.removeProperty(name)
      else element.style.setProperty(name, value)
    }
  }

  /** First all questions to the browser and then all changes, because each change after a question costs time. */
  private write(all: Shown[]): void {
    const leaves = all.flatMap(({ leaf }) => leaf ?? [])
    for (const leaf of leaves) leaf.look()
    for (const leaf of leaves) leaf.show(leaf.source)
  }

  /** Puts what is in this part in the right order, with what is new and without what is gone. Returns what is new. */
  arrange(parent: TreeID | undefined): HTMLElement[] {
    const box = parent ? this.shown.get(parent)?.element : this.page.body
    if (!box || (parent && !this.parts.isThere(parent))) return []
    const before = new Set(this.shown.keys())
    const wanted = this.parts.children(parent).flatMap((id) => {
      const known = this.shown.get(id)
      return known ? (known.element ?? []) : (this.one(id) ?? [])
    })
    for (const child of Array.from(box.children)) {
      const id = this.ids.get(child)
      if (id && !this.parts.isThere(id)) this.forget(id)
    }
    wanted.forEach((element, place) => {
      if (box.children[place] !== element) box.insertBefore(element, box.children[place] ?? null)
    })
    while (box.children.length > wanted.length) box.lastElementChild?.remove()
    this.write(Array.from(this.shown.values()).filter(({ id }) => !before.has(id)))
    return wanted.filter((element) => !before.has(this.ids.get(element)!))
  }

  private forget(id: TreeID): void {
    const shown = this.shown.get(id)
    shown?.element?.remove()
    for (const child of Array.from(shown?.element?.children ?? [])) {
      const inner = this.ids.get(child)
      if (inner && !this.parts.isThere(inner)) this.forget(inner)
    }
    this.shown.delete(id)
  }

  /** Its tag or styles are different now, or it is something else. */
  change(id: TreeID): void {
    const shown = this.shown.get(id)
    if (!shown?.element || !this.parts.isThere(id)) return
    const now = this.parts.now(id)
    const isSame = !shown.isFixed && now.fixed === null && nameOf(now.open) === shown.name && Boolean(now.text) === Boolean(shown.leaf)
    if (!isSame) {
      const old = shown.element
      const element = this.one(id)
      if (!element) return old.remove()
      old.replaceWith(element)
      this.write(this.within(id))
      return
    }
    if (now.open) dress(shown.element, now.open, this.load)
    this.style(shown.element, now)
    if (!shown.leaf) return
    shown.element.contentEditable = String(!this.isLocked)
    shown.leaf.show(now.text?.toString() ?? "")
  }

  private within(id: TreeID): Shown[] {
    const shown = this.shown.get(id)
    return shown ? [shown, ...this.parts.children(id).flatMap((child) => this.within(child))] : []
  }

  lock(isLocked: boolean): void {
    if (this.isLocked === isLocked) return
    this.isLocked = isLocked
    for (const { element, leaf } of this.shown.values()) if (element && leaf) element.contentEditable = String(!isLocked)
  }
}
