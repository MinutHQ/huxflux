import { syntaxTree } from "@codemirror/language"
import type { EditorState } from "@codemirror/state"
import type { SyntaxNode } from "@lezer/common"

import type { TextSelection } from "../messages.ts"
import { safeUrl } from "./safe.ts"

type Mark = TextSelection["marks"][number]

export const MARKS: Record<Mark, { node: string; sign: string }> = {
  bold: { node: "StrongEmphasis", sign: "**" },
  italic: { node: "Emphasis", sign: "*" },
  strike: { node: "Strikethrough", sign: "~~" },
  code: { node: "InlineCode", sign: "`" },
}

/** What is around the selection, the innermost first. */
export function around(state: EditorState, from: number, to: number): SyntaxNode[] {
  const nodes: SyntaxNode[] = []
  // At the end of a word, the user means the word.
  for (const side of from === to ? ([1, -1] as const) : ([1] as const)) {
    for (let node: SyntaxNode | null = syntaxTree(state).resolveInner(from, side); node; node = node.parent) {
      if (node.from <= from && node.to >= to) nodes.push(node)
    }
  }
  return nodes
}

export function linkAt(state: EditorState, from: number, to = from): string | null {
  const link = around(state, from, to).find((node) => node.name === "Link" || node.name === "Autolink")
  const url = link?.getChild("URL") ?? around(state, from, to).find((node) => node.name === "URL")
  return url ? safeUrl(state.sliceDoc(url.from, url.to).replace(/^<|>$/g, "")) : null
}

export function selectionOf(state: EditorState): TextSelection {
  const { from, to } = state.selection.main
  const names = new Set(around(state, from, to).map((node) => node.name))
  const line = state.doc.lineAt(from).text
  const heading = [1, 2, 3, 4, 5, 6].find((level) => names.has(`ATXHeading${level}`) || names.has(`SetextHeading${level}`))
  const list = names.has("OrderedList") ? "ordered" : names.has("BulletList") ? "bullet" : null
  return {
    kind: "text",
    from,
    to,
    marks: (Object.keys(MARKS) as Mark[]).filter((mark) => names.has(MARKS[mark].node)),
    heading: heading ?? 0,
    list: list && /^\s*(>\s*)*([-*+]|\d+[.)])\s+\[[ xX]\]/.test(line) ? "task" : list,
    quote: names.has("Blockquote"),
    link: linkAt(state, from, to),
  }
}
