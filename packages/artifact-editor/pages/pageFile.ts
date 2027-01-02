// What the hub does in Rust, in a few lines, for trying the editor without a hub. Strange pages need the real one.
import type { LoroDoc, TreeID } from "loro-crdt/base64"

import { Parts, type NewPart, type Part } from "../src/page/parts.ts"
import { attributes, isVoid, tokens, withAttribute, without, type Token } from "../src/page/source.ts"

const INLINE = /^(a|abbr|b|br|button|code|del|em|i|img|kbd|label|mark|q|s|small|span|strong|sub|sup|time|u)$/
const TEXT = /^(p|h[1-6]|li|td|th|dt|dd|pre|figcaption|caption|summary|a|button)$/
const ENDS: Record<string, RegExp> = { p: /^(p|div|ul|ol|section|h[1-6]|table)$/, li: /^li$/, td: /^(td|th|tr)$/, th: /^(td|th|tr)$/, tr: /^tr$/ }

interface Node {
  token: Token
  children: Node[]
  end: Token | null
}

function nodesOf(source: string): Node[] {
  const root: Node = { token: { kind: "start", from: 0, to: 0, name: "" }, children: [], end: null }
  const open = [root]
  for (const token of tokens(source)) {
    const last = open.at(-1)!
    if (token.kind === "end") {
      const at = open.findLastIndex((one) => one.token.name === token.name)
      if (at > 0) open.splice(at)[0]!.end = token
    } else {
      if (token.kind === "start" && ENDS[last.token.name]?.test(token.name)) open.pop()
      const node: Node = { token, children: [], end: null }
      open.at(-1)!.children.push(node)
      if (token.kind === "start" && !isVoid(token.name)) open.push(node)
    }
  }
  return root.children
}

const isInline = ({ token, children }: Node): boolean =>
  token.kind === "text" || token.kind === "comment" || (INLINE.test(token.name) && children.every(isInline))

export function fill(doc: LoroDoc, source: string): void {
  const start = /<body[^>]*>/i.exec(source)
  const from = start ? start.index + start[0].length : 0
  const to = source.search(/<\/body>/i)
  const end = to < 0 ? source.length : to
  const body = source.slice(from, end)
  const parts = new Parts(doc)
  const isText = (node: Node) => node.token.kind === "text" && body.slice(node.token.from, node.token.to).trim() !== ""
  const add = (parent: TreeID | undefined, nodes: Node[]): string => {
    let before = ""
    for (const { token, children, end } of nodes) {
      const own = body.slice(token.from, token.to)
      if (token.kind === "comment" || token.kind === "text") {
        const words = own.trim()
        if (token.kind === "comment" || words === "") {
          before += own
          continue
        }
        parts.create({ parent, index: parts.children(parent).length }, { before: before + own.slice(0, own.indexOf(words)), words })
        before = own.slice(own.indexOf(words) + words.length)
        continue
      }
      const part: NewPart = token.kind === "fixed" ? { before, fixed: own } : { before, open: own }
      before = ""
      const isLeaf = token.kind === "start" && !isVoid(token.name) && children.every(isInline) && (TEXT.test(token.name) || children.some(isText))
      if (isLeaf) {
        const last = children.at(-1)
        part.words = body.slice(token.to, end?.from ?? last?.end?.to ?? last?.token.to ?? token.to)
      }
      const id = parts.create({ parent, index: parts.children(parent).length }, { ...part, close: end ? body.slice(end.from, end.to) : "" })
      if (isLeaf || token.kind === "fixed") continue
      const rest = add(id, children)
      if (rest) parts.close(id, rest + (end ? body.slice(end.from, end.to) : ""))
    }
    return before
  }
  const rest = add(undefined, nodesOf(body))
  const around = doc.getMap("around")
  around.set("head", source.slice(0, from))
  around.set("tail", rest + source.slice(end))
}

function startTag({ open, attributes: changed, styles }: Part): string {
  let tag = open
  for (const [name, value] of changed) tag = value === null ? without(tag, name) : withAttribute(tag, name, value)
  for (const [name, value] of styles) {
    const old = attributes(tag)?.all.find((one) => one.name === "style")?.value ?? ""
    const kept = old.split(";").filter((one) => one.trim() !== "" && one.split(":")[0]!.trim() !== name)
    const all = [...kept, ...(value === null ? [] : [`${kept.length > 0 ? " " : ""}${name}: ${value}`])]
    tag = all.length > 0 ? withAttribute(tag, "style", all.join(";")) : without(tag, "style")
  }
  return tag
}

export function written(doc: LoroDoc): string {
  const parts = new Parts(doc)
  const write = (id: TreeID): string => {
    const now = parts.now(id)
    if (now.fixed !== null) return now.before + now.fixed
    const inside = now.text ? now.text.toString() : parts.children(id).map(write).join("")
    return now.before + (now.open ? startTag(now) : "") + inside + now.close
  }
  return parts.around("head") + parts.children(undefined).map(write).join("") + parts.around("tail")
}
