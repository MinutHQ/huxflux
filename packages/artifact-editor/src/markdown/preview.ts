import { syntaxTree } from "@codemirror/language"
import type { EditorState, Extension, Range } from "@codemirror/state"
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view"
import type { SyntaxNode } from "@lezer/common"

const hidden = Decoration.replace({})
const line = (name: string) => Decoration.line({ class: name })
const LINES: Record<string, Decoration> = {
  FencedCode: line("editor-code"),
  CodeBlock: line("editor-code"),
  Blockquote: line("editor-quote"),
  Table: line("editor-table"),
  HorizontalRule: line("editor-rule"),
  HTMLBlock: line("editor-html"),
}
/** Signs that only say how the words between them look. */
const SIGNS = new Set(["EmphasisMark", "StrikethroughMark", "CodeMark"])

class Bullet extends WidgetType {
  override eq(): boolean {
    return true
  }
  toDOM(): HTMLElement {
    const bullet = document.createElement("span")
    bullet.className = "editor-bullet"
    bullet.textContent = "\u2022"
    return bullet
  }
  override ignoreEvent(): boolean {
    return false
  }
}

class Box extends WidgetType {
  constructor(private isDone: boolean) {
    super()
  }
  override eq(other: Box): boolean {
    return other.isDone === this.isDone
  }
  toDOM(view: EditorView): HTMLElement {
    const box = document.createElement("input")
    box.type = "checkbox"
    box.className = "editor-box"
    box.checked = this.isDone
    box.setAttribute("aria-label", "Done")
    box.onmousedown = (event) => event.preventDefault()
    box.onclick = (event) => {
      event.preventDefault()
      if (view.state.readOnly) return
      const from = view.posAtDOM(box) + 1
      view.dispatch({ changes: { from, to: from + 1, insert: this.isDone ? " " : "x" }, userEvent: "input" })
    }
    return box
  }
  override ignoreEvent(): boolean {
    return true
  }
}

/** Whether the user is in there, and so sees it as it is written. */
function isNear(state: EditorState, hasFocus: boolean, from: number, to: number): boolean {
  return hasFocus && state.selection.ranges.some((range) => range.from <= to && range.to >= from)
}

class Look {
  found: Array<Range<Decoration>> = []
  constructor(
    private state: EditorState,
    private hasFocus: boolean,
  ) {}

  private hide(from: number, to: number): void {
    // A line break can't be hidden here, and `\r` already is.
    const end = Math.min(to, this.state.doc.lineAt(from).to)
    if (end > from) this.found.push(hidden.range(from, end))
  }

  private isNearLine(at: number): boolean {
    const { from, to } = this.state.doc.lineAt(at)
    return isNear(this.state, this.hasFocus, from, to)
  }

  add(node: SyntaxNode): void {
    const { name, from, to } = node
    const ofLine = LINES[name]
    if (ofLine) this.addLines(ofLine, from, to)
    if (name === "HeaderMark" && node.parent?.name.startsWith("ATX") && !this.isNearLine(from)) {
      const isFirst = node.parent.from === from
      const space = this.state.sliceDoc(to, to + 1) === " "
      this.hide(from, isFirst && space ? to + 1 : to)
    } else if (name === "QuoteMark" && !this.isNearLine(from)) {
      this.hide(from, this.state.sliceDoc(to, to + 1) === " " ? to + 1 : to)
    } else if (SIGNS.has(name) && node.parent && node.parent.name !== "FencedCode") {
      if (!isNear(this.state, this.hasFocus, node.parent.from, node.parent.to)) this.hide(from, to)
    } else if (name === "Link" || name === "Image") {
      this.addLink(node)
    } else if (name === "ListMark") {
      this.addListMark(node)
    } else if (name === "TaskMarker") {
      const isDone = /x/i.test(this.state.sliceDoc(from, to))
      this.found.push(Decoration.replace({ widget: new Box(isDone) }).range(from, to))
    }
  }

  private addLines(look: Decoration, from: number, to: number): void {
    const { doc } = this.state
    for (let number = doc.lineAt(from).number; number <= doc.lineAt(to).number; number += 1) {
      this.found.push(look.range(doc.line(number).from))
    }
  }

  private addLink({ name, from, to, firstChild, node }: SyntaxNode): void {
    const marks = node.getChildren("LinkMark")
    const [, second] = marks
    if (!firstChild || !second || !node.getChild("URL")) return
    if (name === "Image") this.found.push(Decoration.mark({ class: "editor-picture" }).range(from, to))
    if (isNear(this.state, this.hasFocus, from, to)) return
    this.hide(firstChild.from, firstChild.to)
    this.hide(second.from, to)
  }

  private addListMark({ from, to, parent, nextSibling }: SyntaxNode): void {
    if (parent?.parent?.name !== "BulletList") return
    if (nextSibling?.name === "Task") this.hide(from, to + 1)
    else if (!this.isNearLine(from)) this.found.push(Decoration.replace({ widget: new Bullet() }).range(from, to))
  }
}

function look(view: EditorView): DecorationSet {
  const all = new Look(view.state, view.hasFocus)
  const tree = syntaxTree(view.state)
  for (const { from, to } of view.visibleRanges) {
    tree.iterate({ from, to, enter: ({ node }) => all.add(node) })
  }
  return Decoration.set(all.found, true)
}

/** Shows Markdown nearly as it will look. Nothing in the text is changed, and nothing in it is ever treated as HTML. */
export const preview: Extension = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet
    constructor(view: EditorView) {
      this.decorations = look(view)
    }
    update(update: ViewUpdate) {
      const isNewTree = syntaxTree(update.startState) !== syntaxTree(update.state)
      // While an input method is composing, signs that appear or go would interrupt it.
      if (update.view.composing && !update.docChanged) return
      if (update.docChanged || update.selectionSet || update.viewportChanged || update.focusChanged || isNewTree) {
        this.decorations = look(update.view)
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
)
