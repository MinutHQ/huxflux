import type { Action } from "../messages.ts"
import { cleanText, safeUrl } from "../markdown/safe.ts"
import { canSplit, isHeading } from "./fits.ts"
import type { Selected } from "./leaf.ts"
import { add, remove, type Mark } from "./marks.ts"
import type { PageView } from "./pageView.ts"
import { fromHtml, fromText, type Pasted } from "./paste.ts"
import { asAddress, pictureIn } from "./picture.ts"
import { applied, removal } from "./plan.ts"
import type { Screen, Shown } from "./screen.ts"
import { linkIn } from "./selected.ts"
import { elements, escaped } from "./source.ts"

const LARGEST_PASTE = 2_000_000
const FORMATS: Record<string, Action> = {
  formatBold: { name: "bold" },
  formatItalic: { name: "italic" },
  formatStrikeThrough: { name: "strike" },
  historyUndo: { name: "undo" },
  historyRedo: { name: "redo" },
}
const KEYS: Record<string, Action> = { b: { name: "bold" }, i: { name: "italic" }, e: { name: "code" }, z: { name: "undo" }, y: { name: "redo" } }
/** An input method does these, and a page can't stop them. */
const HELD = new Set(["insertCompositionText", "deleteCompositionText", "insertFromComposition"])

const range = ({ anchor, head }: Selected): [number, number] => [Math.min(anchor, head), Math.max(anchor, head)]
const at = (place: number): Selected => ({ anchor: place, head: place })

/** Turns what the browser wants to do in the words of a block into changes of its source. */
export class Typing {
  constructor(
    private view: PageView,
    private screen: Screen,
  ) {}

  listen(): void {
    const { page } = this.screen
    const on = <Name extends keyof DocumentEventMap>(name: Name, work: (event: DocumentEventMap[Name], shown: Shown | null) => void) =>
      page.addEventListener(name, (event) => work(event, this.screen.find(event.target as Node)))
    on("beforeinput", (event, shown) => shown?.leaf && this.before(event, shown))
    on("input", (_event, shown) => shown?.leaf && this.after(shown))
    on("compositionstart", (_event, shown) => shown?.leaf && (shown.leaf.isHeld = true))
    on("compositionend", (_event, shown) => shown?.leaf && this.release(shown))
    on("keydown", (event, shown) => this.pressed(event, shown))
    on("paste", (event, shown) => this.paste(event, shown))
    on("click", (event, shown) => this.clicked(event, shown))
    on("auxclick", (event) => event.preventDefault())
    on("submit", (event) => event.preventDefault())
    on("dragstart", (event) => event.preventDefault())
    on("dragover", (event) => event.preventDefault())
    on("drop", (event, shown) => {
      event.preventDefault()
      const file = pictureIn(event.dataTransfer)
      if (!file || !shown) return
      this.view.pick(shown.id)
      void this.addPicture(file)
    })
  }

  private clicked(event: MouseEvent, shown: Shown | null): void {
    event.preventDefault()
    if (shown?.leaf && !this.screen.isLocked) {
      const url = (event.metaKey || event.ctrlKey) && shown.leaf.selected ? linkIn(shown.leaf.source, shown.leaf.selected) : null
      const safe = url && safeUrl(url)
      if (safe) this.view.host.follow(safe)
    } else this.view.pick(shown?.id ?? null)
  }

  private pressed(event: KeyboardEvent, shown: Shown | null): void {
    if (event.isComposing) return
    if ((event.metaKey || event.ctrlKey) && !event.altKey) {
      const action = KEYS[event.key.toLowerCase()]
      if (!action) return
      event.preventDefault()
      return this.view.act(event.shiftKey && action.name === "undo" ? { name: "redo" } : action)
    }
    const caret = shown?.leaf?.selected
    const isEmpty = caret && caret.anchor === caret.head
    if (shown?.leaf && isEmpty && event.key === "Backspace" && caret.head <= shown.leaf.start) return this.join(event, shown, -1)
    if (shown?.leaf && isEmpty && event.key === "Delete" && caret.head >= shown.leaf.end) return this.join(event, shown, 1)
    this.view.pressed(event)
  }

  private before(event: InputEvent, shown: Shown): void {
    const { inputType: type, data } = event
    const leaf = shown.leaf!
    if (HELD.has(type) || event.isComposing || leaf.isHeld) return
    const format = FORMATS[type]
    if (format) {
      event.preventDefault()
      return this.view.act(format)
    }
    const target = this.target(event, shown)
    if (!target) return event.preventDefault()
    const [from, to] = range(target)
    const isWords = type === "insertText" || type === "insertReplacementText"
    const text = isWords ? (data ?? event.dataTransfer?.getData("text/plain") ?? "") : ""
    const expected = isWords ? this.view.takeExpected() : null
    if (isWords && !expected && from === to && this.isInRun(shown)) return
    event.preventDefault()
    if (type === "insertParagraph") this.split(shown, target)
    else if (type === "insertLineBreak") this.replace(shown, target, lineBreak(shown))
    else if (isWords) this.write(shown, target, escaped(cleanText(text)), expected)
    else if (type.startsWith("delete")) this.replace(shown, target, "")
  }

  private write(shown: Shown, target: Selected, words: string, marks: Map<Mark, boolean> | null): void {
    this.replace(shown, target, words)
    for (const [mark, isOn] of marks ?? []) {
      const end = shown.leaf!.selected?.head ?? 0
      const { source } = shown.leaf!
      const edits = (isOn ? add : remove)(source, end - words.length, end, mark)
      const opened = edits.filter(({ from, insert }) => from <= end - words.length && insert !== "")
      this.view.edit(shown, edits, at(end + opened.reduce((sum, { insert }) => sum + insert.length, 0)))
    }
  }

  /** The browser can do it by itself, so that a phone keeps what it knows about the word. */
  private isInRun({ leaf }: Shown): boolean {
    const selection = this.screen.page.getSelection()
    return selection?.focusNode?.nodeType === Node.TEXT_NODE && leaf!.toSource(selection.focusNode, 0) >= 0
  }

  private target(event: InputEvent, { leaf, element }: Shown): Selected | null {
    const [first] = event.getTargetRanges?.() ?? []
    if (!first || !element!.contains(first.startContainer) || !element!.contains(first.endContainer)) return leaf!.selected
    return {
      anchor: leaf!.toSource(first.startContainer, first.startOffset),
      head: leaf!.toSource(first.endContainer, first.endOffset),
    }
  }

  private after(shown: Shown): void {
    const leaf = shown.leaf!
    const edit = leaf.written()
    if (edit) return this.view.edit(shown, edit.to > edit.from || edit.insert !== "" ? [edit] : [], at(edit.from + edit.insert.length))
    if (leaf.isHeld) return
    const { selected } = leaf
    leaf.show(leaf.source)
    if (selected) leaf.select(selected)
  }

  private release(shown: Shown): void {
    this.after(shown)
    const leaf = shown.leaf!
    const selected = leaf.selected
    leaf.isHeld = false
    leaf.again()
    if (selected) leaf.select(selected)
    this.view.draw()
  }

  /** Puts something in the place of the selected words. */
  replace(shown: Shown, target: Selected, insert: string, caret = insert.length): void {
    const [from, to] = range(target)
    const edits = removal(shown.leaf!.source, from, to)
    const before = edits.filter((edit) => edit.to <= from).reduce((sum, edit) => sum + edit.to - edit.from, 0)
    if (insert !== "") edits.push({ from, to: from, insert })
    // What is removed at the same place comes after it.
    edits.sort((one, other) => one.from - other.from || one.to - other.to)
    this.view.edit(shown, edits, at(from - before + caret))
  }

  private split(shown: Shown, target: Selected): void {
    if (!canSplit(shown.name)) return this.replace(shown, target, lineBreak(shown))
    const [from] = range(target)
    const source = applied(shown.leaf!.source, removal(shown.leaf!.source, ...range(target)))
    const place = Math.min(from, source.length)
    const open = elements(source).filter((span) => span.start <= place && place <= span.end)
    const tags = open.map((span) => source.slice(span.from, span.start)).join("")
    const ends = open.toReversed().map((span) => source.slice(span.end, span.to)).join("")
    const isAtEnd = place >= shown.leaf!.end || source.slice(place).replace(/<[^>]*>/g, "").trim() === ""
    const words = isAtEnd ? "" : tags + source.slice(place).trimStart()
    const name = isAtEnd && isHeading(shown.name) ? "p" : undefined
    const { parts } = this.view
    const { parent, index } = parts.place(shown.id)
    let made: Shown["id"] | null = null
    this.view.change(
      () => {
        const { text } = parts.now(shown.id)
        if (!text) return
        parts.edit(text, removal(text.toString(), ...range(target)))
        if (!isAtEnd) parts.edit(text, [{ from: place, to: text.length, insert: ends }])
        made = parts.like(shown.id, { parent, index: index + 1 }, words, name)
        parts.end(shown.id)
      },
      { parents: [parent], changed: [shown.id] },
    )
    if (made) this.view.pick(made, at(this.screen.get(made)?.leaf?.start ?? 0))
  }

  /** The words of two blocks become one. */
  private join(event: Event, shown: Shown, step: -1 | 1): void {
    event.preventDefault()
    const { parts } = this.view
    const { parent, index } = parts.place(shown.id)
    const beside = this.screen.get(parts.children(parent)[index + step]!)
    if (!beside) return
    if (!beside.leaf || beside.name === "") return this.view.pick(beside.id)
    const [first, second] = step < 0 ? [beside, shown] : [shown, beside]
    const end = first.leaf!.end
    const words = second.leaf!.source.trim()
    this.view.change(
      () => {
        const { text } = parts.now(first.id)
        if (!text) return
        parts.edit(text, [{ from: end, to: text.length, insert: text.toString().slice(end).trimEnd() + words }])
        parts.remove(second.id)
      },
      { parents: [parent], changed: [first.id] },
    )
    this.view.pick(first.id, at(end))
  }

  private paste(event: ClipboardEvent, shown: Shown | null): void {
    event.preventDefault()
    const data = event.clipboardData
    const html = data?.getData("text/html") ?? ""
    const plain = data?.getData("text/plain") ?? ""
    const file = pictureIn(data)
    if (file && plain === "") return void this.addPicture(file)
    const target = shown?.leaf?.selected
    if (!shown?.leaf || !target || this.screen.isLocked) return
    const found = html !== "" && html.length < LARGEST_PASTE ? fromHtml(html) : []
    const all = found.length > 0 ? found : fromText(plain)
    const [first, ...rest] = all
    if (!first) return
    if (rest.length === 0) this.replace(shown, target, first.words)
    else if (canSplit(shown.name)) this.pasteBlocks(shown, target, first, rest)
    else this.replace(shown, target, all.map(({ words }) => words).join(lineBreak(shown)))
  }

  private pasteBlocks(shown: Shown, target: Selected, first: Pasted, rest: Pasted[]): void {
    const [, to] = range(target)
    const isAtEnd = to >= shown.leaf!.end
    if (!isAtEnd) {
      this.split(shown, target)
      const again = this.screen.get(shown.id)
      if (again?.leaf) this.replace(again, at(again.leaf.end), first.words)
    } else this.replace(shown, target, first.words)
    const { parts } = this.view
    const { parent, index } = parts.place(shown.id)
    let last = shown.id
    const nameOf = (one: Pasted) => (shown.name === "li" || shown.name.startsWith("d") ? undefined : one.name === "li" ? "p" : one.name)
    this.view.change(
      () => rest.forEach((one, place) => (last = parts.like(shown.id, { parent, index: index + 1 + place }, one.words, nameOf(one)))),
      { parents: [parent] },
    )
    this.view.pick(last, at(this.screen.get(last)?.leaf?.end ?? 0))
  }

  private async addPicture(file: Blob): Promise<void> {
    const url = await asAddress(file).catch(() => null)
    if (url) this.view.act({ name: "picture", url })
  }
}

const lineBreak = (shown: Shown) => (shown.name === "pre" ? "\n" : "<br>")
