/** Reads the source of HTML as `crates/documents` does, for the text of one block. */

export interface Token {
  kind: "text" | "start" | "end" | "comment" | "fixed" | "broken"
  from: number
  to: number
  /** In small letters, of a tag and of what is fixed. */
  name: string
}

const VOID = new Set("area base br col embed hr img input link meta param source track wbr".split(" "))
/** They stay as they are, with everything in them. */
const FIXED = new Set(
  "script style template noscript svg math iframe object embed canvas video audio select textarea datalist picture map frameset xmp noembed noframes title".split(" "),
)
const RAW = new Set("script style textarea title xmp iframe noembed noframes".split(" "))

export const isVoid = (name: string): boolean => VOID.has(name)

export interface Attribute {
  name: string
  from: number
  to: number
  value: string | null
}

/** Attributes of the tag that begins at a place, and where another one can come. `null` if it never ends. */
export function attributes(source: string, start = 0): { all: Attribute[]; end: number; close: number } | null {
  const skip = (at: number, wanted: string) => {
    while (at < source.length && wanted.includes(source[at]!)) at += 1
    return at
  }
  const until = (at: number, wanted: string) => {
    while (at < source.length && !wanted.includes(source[at]!)) at += 1
    return at
  }
  const space = " \t\n\r\f"
  const all: Attribute[] = []
  let at = until(start + 1, `${space}/>`)
  if (source[start + 1] === "/") at = until(start + 2, `${space}/>`)
  for (;;) {
    const before = at
    at = skip(at, `${space}/`)
    if (source[at] === ">") return { all, end: before, close: at + 1 }
    if (at >= source.length) return null
    const from = at
    at = until(at + 1, `${space}/>=`)
    const name = source.slice(from, at).toLowerCase()
    const equals = skip(at, space)
    let value: string | null = null
    if (source[equals] === "=") {
      at = skip(equals + 1, space)
      const quote = source[at]
      if (quote === '"' || quote === "'") {
        const end = until(at + 1, quote)
        if (end >= source.length) return null
        value = source.slice(at + 1, end)
        at = end + 1
      } else {
        const end = until(at, `${space}>`)
        value = source.slice(at, end)
        at = end
      }
    }
    all.push({ name, from, to: at, value })
  }
}

const nameAt = (source: string, at: number) => /^[^\s/>]*/.exec(source.slice(at, at + 100))![0].toLowerCase()

function next(source: string, at: number): { kind: Token["kind"]; to: number } {
  const end = source.length
  if (source[at] !== "<") {
    const found = source.indexOf("<", at)
    return { kind: "text", to: found < 0 ? end : found }
  }
  const tag = /^<(\/?)[a-zA-Z]/.exec(source.slice(at, at + 3))
  if (tag) {
    const read = attributes(source, at)
    if (!read || nameAt(source, at + 1) === "plaintext") return { kind: "broken", to: end }
    return { kind: tag[1] ? "end" : "start", to: read.close }
  }
  if (source.startsWith("<!--", at)) {
    const short = /^<!---?>/.exec(source.slice(at, at + 6))
    if (short) return { kind: "comment", to: at + short[0].length }
    const found = /--!?>/g
    found.lastIndex = at + 4
    const match = found.exec(source)
    return match ? { kind: "comment", to: match.index + match[0].length } : { kind: "broken", to: end }
  }
  if (/^<[!?/]/.test(source.slice(at, at + 2))) {
    const found = source.indexOf(">", at)
    return found < 0 ? { kind: "broken", to: end } : { kind: "comment", to: found + 1 }
  }
  const found = source.indexOf("<", at + 1)
  return { kind: "text", to: found < 0 ? end : found }
}

function endOfRaw(source: string, from: number, name: string): number {
  const found = new RegExp(`</${name}[\\s/>]`, "gi")
  found.lastIndex = from
  return found.exec(source)?.index ?? source.length
}

/** All of them together are the source again. */
export function tokens(source: string): Token[] {
  const all: Token[] = []
  let at = 0
  while (at < source.length) {
    const { kind, to } = next(source, at)
    const name = kind === "start" ? nameAt(source, at + 1) : kind === "end" ? nameAt(source, at + 2) : ""
    const token: Token = { kind, from: at, to, name }
    at = to
    if (kind === "start" && FIXED.has(name)) at = endOfFixed(source, token)
    const last = all.at(-1)
    if (token.kind === "text" && last?.kind === "text") last.to = at
    else all.push(token)
  }
  return all
}

function endOfFixed(source: string, token: Token): number {
  token.kind = "fixed"
  const { name } = token
  const isShort = source.slice(token.from, token.to).endsWith("/>") && (name === "svg" || name === "math")
  if (isVoid(name) || isShort) return token.to
  let depth = 1
  let at = token.to
  while (depth > 0 && at < source.length) {
    if (RAW.has(name)) at = endOfRaw(source, at, name)
    if (at >= source.length) break
    const { kind, to } = next(source, at)
    const inner = kind === "start" ? nameAt(source, at + 1) : kind === "end" ? nameAt(source, at + 2) : ""
    if (inner === name && kind === "end") depth -= 1
    else if (inner === name && !source.slice(at, to).endsWith("/>")) depth += 1
    at = to
    if (kind === "start" && inner !== name && RAW.has(inner)) at = endOfRaw(source, at, inner)
  }
  token.to = at
  return at
}

export const nameOf = (open: string): string => (/^<[a-zA-Z]/.test(open) ? nameAt(open, 1) : "")

/** The same tag, for an element with another name. */
export const renamed = (tag: string, name: string): string => tag.replace(/(<\/?)[^\s/>]+(?=[^<]*$)/, `$1${name}`)

/** Without one of its attributes. */
export function without(open: string, name: string): string {
  const found = attributes(open)?.all.find((one) => one.name === name)
  return found ? open.slice(0, found.from).trimEnd() + open.slice(found.to) : open
}

/** With another value of an attribute, and everything else as it was. */
export function withAttribute(open: string, name: string, value: string): string {
  const read = attributes(open)
  if (!read) return open
  const words = `${name}="${escaped(value).replaceAll('"', "&quot;")}"`
  const found = read.all.find((one) => one.name === name)
  if (found) return open.slice(0, found.from) + words + open.slice(found.to)
  return `${open.slice(0, read.end)} ${words}${open.slice(read.end)}`
}

/** As it has to be written in a file, so that it is shown as these words. */
export function escaped(words: string): string {
  return words.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll("\u00a0", "&nbsp;")
}

export interface Span {
  name: string
  from: number
  /** Where its content begins and ends. */
  start: number
  end: number
  to: number
}

/** Each element in a text that has an end. */
export function elements(source: string, all = tokens(source)): Span[] {
  const open: Token[] = []
  const found: Span[] = []
  for (const token of all) {
    if (token.kind === "start" && !isVoid(token.name)) open.push(token)
    if (token.kind !== "end") continue
    const place = open.findLastIndex((one) => one.name === token.name)
    if (place < 0) continue
    const [start] = open.splice(place, 1)
    found.push({ name: token.name, from: start!.from, start: start!.to, end: token.from, to: token.to })
  }
  return found.sort((one, other) => one.from - other.from)
}
