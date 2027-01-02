import type { Extension } from "@codemirror/state"
import { EditorView } from "@codemirror/view"

import { linkTarget, safeUrl } from "./safe.ts"

const LARGEST = 2_000_000
const DEEPEST = 100
const LEFT_OUT = new Set(["SCRIPT", "STYLE", "HEAD", "TEMPLATE", "NOSCRIPT", "IFRAME", "OBJECT", "SVG", "svg", "IMG"])
const BLOCKS = new Set(["P", "DIV", "SECTION", "ARTICLE", "UL", "OL", "TABLE", "TR", "HEADER", "FOOTER", "MAIN"])
const SIGNS: Record<string, string> = { B: "**", STRONG: "**", I: "*", EM: "*", S: "~~", DEL: "~~", CODE: "`" }

/** Turns copied formatted text into Markdown. Nothing of the HTML itself is kept, and nothing in it is loaded or run. */
export function toMarkdown(html: string): string {
  const page = new DOMParser().parseFromString(html, "text/html")
  return inside(page.body, 0).replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim()
}

function inside(node: Node, depth: number): string {
  if (depth > DEEPEST) return node.textContent ?? ""
  return Array.from(node.childNodes, (child) => one(child, depth + 1)).join("")
}

function one(node: Node, depth: number): string {
  if (node.nodeType === Node.TEXT_NODE) return (node.textContent ?? "").replace(/\s+/g, " ").replace(/([\\`*_[\]<])/g, "\\$1")
  if (!(node instanceof Element) || LEFT_OUT.has(node.tagName)) return ""
  const { tagName: tag } = node
  if (tag === "BR") return "\n"
  if (tag === "HR") return "\n\n---\n\n"
  if (tag === "PRE") return `\n\n\`\`\`\n${(node.textContent ?? "").replace(/\n$/, "").replaceAll("```", "` ` `")}\n\`\`\`\n\n`
  if (tag === "CODE") return wrapped((node.textContent ?? "").replaceAll("`", "'"), "`")
  const text = inside(node, depth)
  const level = /^H([1-6])$/.exec(tag)?.[1]
  if (level) return `\n\n${"#".repeat(Number(level))} ${text.trim()}\n\n`
  if (tag === "LI") return item(node, text)
  if (tag === "BLOCKQUOTE") return `\n\n${text.trim().replace(/^/gm, "> ")}\n\n`
  if (tag === "A") return anchor(node, text)
  if (tag === "TD" || tag === "TH") return `${text.trim()} | `
  const sign = SIGNS[tag]
  if (sign) return wrapped(text, sign)
  return BLOCKS.has(tag) ? `\n\n${text.trim()}\n\n` : text
}

function wrapped(text: string, sign: string): string {
  const words = text.trim()
  // Word processors put a bold element around everything.
  if (words === "" || words.includes("\n")) return text
  return text.replace(words, () => `${sign}${words}${sign}`)
}

function item(node: Element, text: string): string {
  const list = node.parentElement
  const place = list ? Array.from(list.children).indexOf(node) + 1 : 1
  const sign = list?.tagName === "OL" ? `${place}. ` : "- "
  return `\n${sign}${text.trim().replace(/\n+/g, "\n").replace(/\n/g, `\n${" ".repeat(sign.length)}`)}`
}

function anchor(node: Element, text: string): string {
  const url = safeUrl(node.getAttribute("href") ?? "")
  const isAddress = url !== null && /^[a-z]+:/i.test(url)
  return isAddress && text.trim() !== "" ? `[${text.trim()}](${linkTarget(url)})` : text
}

export const paste: Extension = EditorView.domEventHandlers({
  paste(event, view) {
    const { clipboardData: data } = event
    const html = data?.getData("text/html") ?? ""
    const plain = data?.getData("text/plain") ?? ""
    // Code editors add HTML that only colours the text.
    const isFormatted = /<(h[1-6]|li|a|b|strong|em|i|blockquote|table)[\s>]/i.test(html)
    if (!isFormatted || html.length > LARGEST || view.state.readOnly) return false
    const text = toMarkdown(html) || plain
    event.preventDefault()
    view.dispatch(view.state.replaceSelection(text), { userEvent: "input.paste", scrollIntoView: true })
    return true
  },
  // A file that is dropped would replace the whole page in some browsers.
  drop(event) {
    if ((event.dataTransfer?.files.length ?? 0) === 0) return false
    event.preventDefault()
    return true
  },
})
