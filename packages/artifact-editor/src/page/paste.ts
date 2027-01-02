import { safeUrl, cleanText } from "../markdown/safe.ts"
import { escaped, withAttribute } from "./source.ts"

/** A paragraph, heading or item that was copied, with its words as source. */
export interface Pasted {
  name: string
  words: string
}

const LEFT_OUT = new Set("script style head template noscript iframe object svg math img video audio canvas select textarea input button title".split(" "))
const MARKS: Record<string, string> = { b: "strong", strong: "strong", i: "em", em: "em", s: "s", del: "s", strike: "s", code: "code", u: "u", sub: "sub", sup: "sup" }
const BLOCK = /^(p|div|h[1-6]|li|ul|ol|table|tr|td|th|section|article|header|footer|main|blockquote|pre|dl|dt|dd|figure|figcaption|aside|nav|form)$/
const DEEPEST = 100

/** Only words, links and simple marks come in. No styles, classes, pictures or anything that could do something. */
export function fromHtml(html: string): Pasted[] {
  const page = new DOMParser().parseFromString(html, "text/html")
  const all: Pasted[] = []
  let current: Pasted = { name: "p", words: "" }
  const finish = (name: string) => {
    const words = current.words.trim()
    if (words.replace(/<[^>]*>/g, "").trim() !== "") all.push({ ...current, words })
    current = { name, words: "" }
  }
  const look = (node: Node, name: string, depth: number) => {
    if (depth > DEEPEST) return
    for (const child of Array.from(node.childNodes)) {
      if (child.nodeType === Node.TEXT_NODE) current.words += escaped(cleanText(child.textContent ?? "").replace(/[ \t\r\n\f]+/g, " "))
      if (child.nodeType !== Node.ELEMENT_NODE) continue
      const element = child as Element
      const tag = element.localName
      if (LEFT_OUT.has(tag)) continue
      if (tag === "br") current.words += "<br>"
      else if (BLOCK.test(tag)) {
        const inner = /^(h[1-6]|li)$/.test(tag) ? tag : name
        finish(inner)
        look(element, inner, depth + 1)
        finish(name)
      } else {
        const open = opening(element)
        current.words += open
        look(element, name, depth + 1)
        if (open) current.words += `</${/^<(\w+)/.exec(open)?.[1]}>`
      }
    }
  }
  look(page.body, "p", 0)
  finish("p")
  return all
}

function opening(element: Element): string {
  const mark = MARKS[element.localName]
  // Word processors put a bold element around everything that says it isn't bold.
  if (mark) return /font-weight:\s*(normal|400)/.test(element.getAttribute("style") ?? "") ? "" : `<${mark}>`
  if (element.localName !== "a") return ""
  const url = safeUrl(element.getAttribute("href") ?? "")
  return url && /^[a-z]+:/i.test(url) ? withAttribute("<a>", "href", url) : ""
}

export function fromText(text: string): Pasted[] {
  const lines = cleanText(text).split(/\r\n|\r|\n/)
  const words = lines.map((line) => escaped(line).trimEnd())
  const filled = words.filter((line) => line !== "")
  return filled.length < 2 ? [{ name: "p", words: filled[0] ?? "" }] : filled.map((line) => ({ name: "p", words: line }))
}
