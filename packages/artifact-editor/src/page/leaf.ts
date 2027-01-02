import { copied, decode, made, type Load } from "./copy.ts"
import { difference, plan, type Edit, type Plan, type Run } from "./plan.ts"
import { escaped, nameOf } from "./source.ts"

/** Places in the source of a text. Both are the same without selected words. */
export interface Selected {
  anchor: number
  head: number
}

interface Shown {
  run: Run
  node: Text
}

/** The text of one block: what the screen shows of its source, and which place is where. */
export class Leaf {
  source = ""
  private collapses: boolean | null = null
  private plan: Plan = { steps: [], shape: "" }
  private runs: Shown[] = []
  /** Where elements are that aren't text. */
  private spans = new Map<Node, { from: number; to: number; inner: number }>()
  /** An input method is in the middle of a word, and would lose it if anything on the screen changed. */
  isHeld = false

  constructor(
    readonly element: HTMLElement,
    private load: Load,
  ) {}

  /** Ask for it before changing anything on the screen, because the browser has to look at all styles. */
  look(): void {
    if (this.collapses !== null) return
    const style = this.element.ownerDocument.defaultView?.getComputedStyle(this.element)
    this.collapses = !/^(pre|break)/.test(style?.whiteSpace ?? "")
  }

  show(source: string): void {
    this.look()
    if (this.collapses) this.element.style.setProperty("white-space-collapse", "preserve")
    const before = this.plan
    this.source = source
    this.plan = plan(source, this.collapses ?? true, decode)
    if (this.isHeld) return
    const isSame = before.shape === this.plan.shape && this.runs.length > 0 && this.isWhole()
    if (isSame) this.write()
    else this.build()
  }

  private get all(): Run[] {
    return this.plan.steps.filter((step) => step.kind === "run")
  }

  private isWhole(): boolean {
    const nodes = this.textNodes()
    return nodes.length === this.runs.length && nodes.every((node, place) => node === this.runs[place]?.node)
  }

  private textNodes(): Text[] {
    const found: Text[] = []
    const look = (node: Node) => {
      for (const child of Array.from(node.childNodes)) {
        if (child.nodeType === Node.TEXT_NODE) found.push(child as Text)
        else if (!this.isAtom(child)) look(child)
      }
    }
    look(this.element)
    return found
  }

  private isAtom(node: Node): boolean {
    return (node as HTMLElement).contentEditable === "false" || ["BR", "IMG", "WBR"].includes(node.nodeName)
  }

  private write(): void {
    this.all.forEach((run, place) => {
      const { node } = this.runs[place]!
      if (node.data !== run.shown) node.data = run.shown
      this.runs[place] = { run, node }
    })
    let place = 0
    const spans = Array.from(this.spans.values())
    for (const step of this.plan.steps) {
      if (step.kind !== "open" && step.kind !== "atom") continue
      const span = spans[place]
      if (span) Object.assign(span, { from: step.from, inner: step.to, to: step.to })
      place += 1
    }
    this.fill()
  }

  private build(): void {
    const frame = this.element.ownerDocument
    this.runs = []
    this.spans.clear()
    const parents: HTMLElement[] = [this.element]
    this.element.replaceChildren()
    for (const step of this.plan.steps) {
      const parent = parents.at(-1)!
      if (step.kind === "run") {
        const node = frame.createTextNode(step.shown)
        this.runs.push({ run: step, node })
        parent.append(node)
      } else if (step.kind === "open") {
        const element = made(frame, step.source, nameOf(step.source), this.load)
        this.spans.set(element, { from: step.from, inner: step.to, to: step.to })
        parent.append(element)
        parents.push(element)
      } else if (step.kind === "close") {
        const span = this.spans.get(parent)
        if (span) span.to = step.to
        if (parents.length > 1) parents.pop()
      } else parent.append(this.atom(frame, step))
    }
    this.fill()
  }

  private atom(frame: Document, { name, source, from, to }: { name: string; source: string; from: number; to: number }): Node {
    const nodes = copied(frame, source, this.load)
    let element = nodes[0] as HTMLElement
    if (nodes.length !== 1 || element.nodeType !== Node.ELEMENT_NODE) {
      element = frame.createElement("x-piece")
      element.append(...nodes)
    }
    if (name !== "br") element.contentEditable = "false"
    this.spans.set(element, { from, to, inner: to })
    return element
  }

  /** An empty line would have no height, and no place for the cursor. */
  private fill(): void {
    const last = this.element.lastChild
    const filler = last?.nodeName === "BR" && (last as Element).hasAttribute("data-filler") ? last : null
    const text = this.all.map((run) => run.shown).join("")
    const hasAtoms = this.plan.steps.some((step) => step.kind === "atom")
    const lastSeen = this.plan.steps.findLast((step) => step.kind === "atom" || (step.kind === "run" && step.shown !== ""))
    const endsLine = lastSeen?.kind === "atom" ? lastSeen.name === "br" : !this.collapses && text.endsWith("\n")
    const isNeeded = (text === "" && !hasAtoms) || endsLine
    if (isNeeded && !filler) {
      const made = this.element.ownerDocument.createElement("br")
      made.setAttribute("data-filler", "")
      this.element.append(made)
    } else if (!isNeeded) filler?.remove()
  }

  private get view(): Window & typeof globalThis {
    return this.element.ownerDocument.defaultView as Window & typeof globalThis
  }

  /** What the browser or an input method has written on the screen, as a change of the source. */
  written(): Edit | null {
    const nodes = this.textNodes()
    const isWhole = nodes.length === this.runs.length && nodes.every((node, at) => node === this.runs[at]?.node)
    const selection = this.view.getSelection()
    const caretIn = (node: Node, length: number) => (selection?.focusNode === node ? selection.focusOffset : length)
    if (isWhole) {
      const changed = this.runs.filter(({ run, node }) => node.data !== run.shown)
      const [one] = changed
      if (!one) return null
      if (changed.length === 1) {
        const edit = difference(one.run.shown, one.node.data, caretIn(one.node, one.node.length))
        const [from, to] = [one.run.places[edit.from] ?? 0, one.run.places[edit.to] ?? 0]
        if (this.isHeld) this.take(one, edit, from, to)
        return { ...edit, from, to }
      }
    }
    // More than one piece is different. It can wait until the word is done.
    if (this.isHeld) return null
    const old = this.runs.map(({ run }) => run.shown).join("")
    let now = ""
    let caret: number | null = null
    for (const node of nodes) {
      if (selection?.focusNode === node) caret = now.length + selection.focusOffset
      now += node.data
    }
    if (old === now) return null
    const edit = difference(old, now, caret ?? now.length)
    return { ...edit, from: this.place(edit.from), to: Math.max(this.place(edit.from), this.place(edit.to)) }
  }

  /** What is on the screen now has its places in the source that comes next. */
  private take({ run, node }: Shown, edit: Edit, from: number, to: number): void {
    const count = node.data.length - run.shown.length + edit.to - edit.from
    const letters = Array.from({ length: count }, (_, at) => from + escaped(node.data.slice(edit.from, edit.from + at)).length)
    const moved = edit.insert.length - (to - from)
    run.places = [...run.places.slice(0, edit.from), ...letters, ...run.places.slice(edit.to).map((place) => place + moved)]
    run.shown = node.data
    const later = this.runs.slice(this.runs.findIndex((one) => one.node === node) + 1)
    for (const one of later) one.run.places = one.run.places.map((place) => place + moved)
  }

  /** Where a letter is, counted over all runs. */
  private place(at: number): number {
    let before = 0
    for (const { run } of this.runs) {
      if (at <= before + run.shown.length && run.shown !== "") return run.places[at - before] ?? 0
      before += run.shown.length
    }
    return this.runs.at(-1)?.run.places.at(-1) ?? this.start
  }

  /** The screen can be anything after the browser has changed it. */
  again(): void {
    this.plan = { ...this.plan, shape: "\u0001" }
    this.show(this.source)
  }

  /** Others have changed the source while the screen has to stay. */
  shift(move: (place: number) => number): void {
    for (const { run } of this.runs) run.places = run.places.map(move)
  }

  get start(): number {
    return this.all.find((run) => run.shown !== "")?.places[0] ?? this.all[0]?.places.at(-1) ?? 0
  }

  get end(): number {
    const last = this.plan.steps.findLast((step) => step.kind === "atom" || (step.kind === "run" && step.shown !== ""))
    if (!last) return this.start
    return last.kind === "run" ? last.places.at(-1)! : last.kind === "atom" ? last.to : this.source.length
  }

  /** Where a place on the screen is in the source. */
  toSource(node: Node, offset: number): number {
    const text = this.runs.find((one) => one.node === node)
    if (text) return text.run.places[Math.min(offset, text.run.shown.length)] ?? 0
    const next = node.childNodes[offset]
    const first = next && this.runs.find((one) => next === one.node || next.contains(one.node))
    if (next && this.spans.has(next)) return this.spans.get(next)!.from
    if (first) return first.run.places[0] ?? 0
    const before = this.runs.findLast((one) => node.contains(one.node))
    const atom = Array.from(node.childNodes).slice(0, offset).findLast((child) => this.spans.has(child))
    return Math.max(before?.run.places.at(-1) ?? 0, atom ? this.spans.get(atom)!.to : (this.spans.get(node)?.inner ?? 0))
  }

  toScreen(place: number): [Node, number] {
    for (const { run, node } of this.runs) {
      const [first, last] = [run.places[0] ?? 0, run.places.at(-1) ?? 0]
      if (place < first || place > last || (run.shown === "" && this.runs.length > 1)) continue
      const at = run.places.findLastIndex((one) => one <= place)
      return [node, Math.min(Math.max(at, 0), run.shown.length)]
    }
    for (const [node, { from, to }] of this.spans) {
      const parent = node.parentNode
      if (!parent || (from !== place && to !== place)) continue
      return [parent, Array.from(parent.childNodes).indexOf(node as ChildNode) + (to === place ? 1 : 0)]
    }
    const next = this.runs.find(({ run }) => run.shown !== "" && (run.places[0] ?? 0) >= place)
    if (next) return [next.node, 0]
    const last = this.runs.findLast(({ run }) => run.shown !== "")
    return last ? [last.node, last.node.length] : [this.element, 0]
  }

  get selected(): Selected | null {
    const selection = this.view.getSelection()
    const { anchorNode, focusNode } = selection ?? {}
    if (!selection || !anchorNode || !focusNode) return null
    if (!this.element.contains(anchorNode) || !this.element.contains(focusNode)) return null
    return { anchor: this.toSource(anchorNode, selection.anchorOffset), head: this.toSource(focusNode, selection.focusOffset) }
  }

  select({ anchor, head }: Selected): void {
    const selection = this.view.getSelection()
    const [from, to] = [this.toScreen(anchor), this.toScreen(head)]
    if (selection?.anchorNode === from[0] && selection.anchorOffset === from[1] && selection.focusNode === to[0] && selection.focusOffset === to[1]) return
    selection?.setBaseAndExtent(...from, ...to)
  }

  range({ anchor, head }: Selected): Range {
    const range = this.element.ownerDocument.createRange()
    range.setStart(...this.toScreen(Math.min(anchor, head)))
    range.setEnd(...this.toScreen(Math.max(anchor, head)))
    return range
  }

  /** Where these words are on the screen, for the cursors of others. */
  boxes(selected: Selected): DOMRect[] {
    const found = Array.from(this.range(selected).getClientRects())
    return found.length > 0 ? found : [this.element.getBoundingClientRect()]
  }
}
