import type { Edit } from "./plan.ts"
import { elements, escaped, tokens, withAttribute, type Span } from "./source.ts"

export type Mark = "bold" | "italic" | "strike" | "code"

const NAMES: Record<Mark | "link", string[]> = {
  bold: ["strong", "b"],
  italic: ["em", "i"],
  strike: ["s", "del", "strike"],
  code: ["code"],
  link: ["a"],
}
export const MARKS: Mark[] = ["bold", "italic", "strike", "code"]

const spans = (source: string, mark: Mark | "link"): Span[] =>
  elements(source).filter(({ name }) => NAMES[mark].includes(name))

/** The words in a part of a text, without tags and the spaces at its ends. */
function wordsIn(source: string, from: number, to: number): Array<{ from: number; to: number }> {
  return tokens(source)
    .filter(({ kind }) => kind === "text" || kind === "fixed")
    .map((token) => ({ from: Math.max(token.from, from), to: Math.min(token.to, to) }))
    .filter((part) => part.from < part.to)
}

/** Whether all words of it have this, or the place where the next one comes. */
export function has(source: string, from: number, to: number, mark: Mark | "link"): boolean {
  const all = spans(source, mark)
  const isIn = (start: number, end: number) => all.some((span) => span.start <= start && end <= span.end)
  const words = wordsIn(source, from, to)
  return words.length === 0 ? isIn(from, from) : words.every((part) => isIn(part.from, part.to))
}

/** The link at a place, with its tags. */
export function linkAt(source: string, from: number, to: number): Span | null {
  return spans(source, "link").find((span) => span.start <= from && to <= span.end) ?? null
}

export function add(source: string, from: number, to: number, mark: Mark | "link", url = ""): Edit[] {
  const name = NAMES[mark][0]!
  const open = mark === "link" ? withAttribute("<a>", "href", url) : `<${name}>`
  const marked = spans(source, mark)
  const inside = elements(source).filter((span) => span.from >= from && span.to <= to)
  const edits: Edit[] = []
  let current: { from: number; to: number } | null = null
  const finish = () => {
    if (current) edits.push({ from: current.from, to: current.from, insert: open }, { from: current.to, to: current.to, insert: `</${name}>` })
    current = null
  }
  const extend = (start: number, end: number) => {
    current = { from: current?.from ?? start, to: end }
  }
  let passed = from
  for (const token of tokens(source)) {
    if (token.to <= passed || token.from >= to) continue
    const isMarked = marked.some((span) => span.from <= token.from && token.to <= span.to)
    const whole = token.kind === "start" ? inside.find((span) => span.from === token.from) : undefined
    const isClean = whole && !marked.some((span) => span.from < whole.to && whole.from < span.to)
    if (isMarked || token.kind === "end" || (token.kind === "start" && token.name !== "img" && !isClean)) finish()
    else if (whole) {
      extend(whole.from, whole.to)
      passed = whole.to
    } else extend(Math.max(token.from, from), Math.min(token.to, to))
  }
  finish()
  return edits
}

export function remove(source: string, from: number, to: number, mark: Mark | "link"): Edit[] {
  const edits: Edit[] = []
  for (const span of spans(source, mark)) {
    if (span.end <= from && span.start < from) continue
    if (span.start >= to && from < to) continue
    if (from > span.end || to < span.start) continue
    const hasBefore = from > span.start
    const hasAfter = to < span.end
    edits.push(hasBefore ? { from, to: from, insert: `</${span.name}>` } : { from: span.from, to: span.start, insert: "" })
    const open = source.slice(span.from, span.start)
    edits.push(hasAfter ? { from: to, to, insert: open } : { from: span.end, to: span.to, insert: "" })
  }
  return inOrder(edits)
}

/** A link for the words, another address for the one that is there, or none. First take away those within. */
export function link(source: string, from: number, to: number, url: string): Edit[] {
  const found = linkAt(source, from, to)
  if (url === "") return found ? remove(source, found.start, found.end, "link") : remove(source, from, to, "link")
  if (found) return [{ from: found.from, to: found.start, insert: withAttribute(source.slice(found.from, found.start), "href", url) }]
  if (from === to) return [{ from, to, insert: `${withAttribute("<a>", "href", url)}${escaped(url)}</a>` }]
  return add(source, from, to, "link", url)
}

/** So that they can be made from the last to the first. */
function inOrder(edits: Edit[]): Edit[] {
  return edits.sort((one, other) => one.from - other.from || one.to - other.to)
}
