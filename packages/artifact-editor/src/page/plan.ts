import { escaped, isVoid, tokens, type Token } from "./source.ts"

/** A piece of text that is one text node on the screen. */
export interface Run {
  kind: "run"
  shown: string
  /** Where each letter of `shown` begins in the source, and where the last one ends. */
  places: number[]
}

export type Step =
  | Run
  | { kind: "open"; source: string; from: number; to: number }
  | { kind: "close"; from: number; to: number }
  /** A picture, a line break, or something else that is one piece. */
  | { kind: "atom"; name: string; source: string; from: number; to: number }

const PIECES = /&(?:#\d+|#x[\da-f]+|[a-z][a-z\d]*);?|[ \t\n\r\f]+|[^&]/giu

export interface Plan {
  steps: Step[]
  /** The same as long as only words are different. */
  shape: string
}

/** What the screen shows of the source of a text. `decode` turns `&amp;` and the like into letters. */
export function plan(source: string, collapses: boolean, decode: (entity: string) => string): Plan {
  const steps: Step[] = []
  const open: Array<{ name: string; source: string }> = []
  let isAfterSpace = true
  const close = (token: Token) => {
    const place = open.findLastIndex((one) => one.name === token.name)
    if (place < 0) return
    const crossed = open.splice(place + 1)
    open.pop()
    const at = { from: token.to, to: token.to }
    for (const _ of crossed) steps.push({ kind: "close", ...at })
    steps.push({ kind: "close", from: token.from, to: token.to })
    for (const one of crossed) {
      steps.push({ kind: "open", source: one.source, ...at })
      open.push(one)
    }
  }
  for (const token of tokens(source)) {
    const { kind, name, from, to } = token
    const words = source.slice(from, to)
    if (kind === "text" || kind === "broken") {
      const run = read(words, from, collapses, isAfterSpace, decode)
      if (run.shown !== "") isAfterSpace = /[ \n]$/.test(run.shown)
      steps.push(run)
    } else if (kind === "end") close(token)
    else if (kind === "fixed" || (kind === "start" && isVoid(name))) {
      steps.push({ kind: "atom", name, source: words, from, to })
      isAfterSpace = name === "br"
    } else if (kind === "start") {
      steps.push({ kind: "open", source: words, from, to })
      open.push({ name, source: words })
    }
  }
  for (const _ of open) steps.push({ kind: "close", from: source.length, to: source.length })
  if (collapses) trimEnd(steps, source)
  const shape = steps.map((step) => (step.kind === "run" ? "\0" : step.kind === "close" ? "</>" : step.source))
  return { steps, shape: shape.join("") }
}

function read(words: string, from: number, collapses: boolean, isAfterSpace: boolean, decode: (entity: string) => string): Run {
  let shown = ""
  let last = from
  const places: number[] = []
  const add = (letters: string, start: number, end: number) => {
    for (let at = 0; at < letters.length; at += 1) places.push(at === 0 ? start : end)
    shown += letters
    last = end
  }
  for (const { 0: piece, index } of words.matchAll(PIECES)) {
    const [start, end] = [from + index, from + index + piece.length]
    if (collapses && /^[ \t\n\r\f]/.test(piece)) {
      const isSeen = shown === "" ? !isAfterSpace : !shown.endsWith(" ")
      if (isSeen) add(" ", start, end)
      else if (shown === "") last = end
    } else if (piece === "\r\n") add("\n", start, end)
    else if (piece.length > 1 && piece.startsWith("&")) {
      const letters = decode(piece)
      if (letters === piece) for (let at = 0; at < piece.length; at += 1) add(piece[at]!, start + at, start + at + 1)
      else add(letters, start, end)
    } else for (let at = 0; at < piece.length; at += 1) add(piece[at]!, start + at, start + at + 1)
  }
  places.push(last)
  return { kind: "run", shown, places }
}

/** A line break in the file after the last word isn't a part of the text. A space that somebody has just typed is. */
function trimEnd(steps: Step[], source: string): void {
  const last = steps.findLast((step) => step.kind !== "close")
  if (last?.kind !== "run" || !last.shown.endsWith(" ")) return
  const start = last.places.at(-2) ?? 0
  const space = source.slice(start, last.places.at(-1))
  const line = space.search(/[\r\n]/)
  if (line < 0) return
  last.places.pop()
  if (line > 0) last.places.push(start + line)
  else last.shown = last.shown.slice(0, -1)
}

export interface Edit {
  from: number
  to: number
  insert: string
}

/** What takes the words and pictures out of a part of a text. Tags stay, unless nothing is left between them. */
export function removal(source: string, from: number, to: number): Edit[] {
  const edits: Edit[] = []
  const open: Array<{ token: Token; isEmpty: boolean }> = []
  for (const token of tokens(source)) {
    if (token.to <= from || token.from >= to) {
      for (const one of open) one.isEmpty = false
      continue
    }
    const isInside = token.from >= from && token.to <= to
    if (token.kind === "start" && !isVoid(token.name)) {
      if (isInside) open.push({ token, isEmpty: true })
    } else if (token.kind === "end") {
      const found = open.findLastIndex((one) => one.token.name === token.name)
      const [start] = found < 0 ? [] : open.splice(found, 1)
      if (!start?.isEmpty || !isInside) continue
      edits.push({ from: start.token.from, to: start.token.to, insert: "" }, { from: token.from, to: token.to, insert: "" })
    } else edits.push({ from: Math.max(token.from, from), to: Math.min(token.to, to), insert: "" })
  }
  return edits.sort((one, other) => one.from - other.from)
}

export function applied(source: string, edits: Edit[]): string {
  return edits.toReversed().reduce((all, { from, to, insert }) => all.slice(0, from) + insert + all.slice(to), source)
}

/** What differs between what is shown and what an input method or the browser made of it. */
export function difference(old: string, now: string, caret: number): { from: number; to: number; insert: string } {
  const most = Math.min(old.length, now.length)
  let same = 0
  while (same < Math.min(most, now.length - caret) && old[old.length - 1 - same] === now[now.length - 1 - same]) same += 1
  let start = 0
  while (start < most - same && old[start] === now[start]) start += 1
  while (same < most - start && old[old.length - 1 - same] === now[now.length - 1 - same]) same += 1
  return { from: start, to: old.length - same, insert: escaped(now.slice(start, now.length - same)) }
}
