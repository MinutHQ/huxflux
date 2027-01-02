import type { PageSelection, StyleName } from "../messages.ts"
import type { Selected } from "./leaf.ts"
import { MARKS, has, linkAt } from "./marks.ts"
import type { Parts } from "./parts.ts"
import type { Screen, Shown } from "./screen.ts"
import { attributes } from "./source.ts"
import { decode } from "./copy.ts"

const STYLES: StyleName[] = [
  "color",
  "background-color",
  "border-radius",
  "font-size",
  "font-weight",
  "gap",
  "line-height",
  "text-align",
  "width",
  "max-width",
  "margin-top",
  "margin-right",
  "margin-bottom",
  "margin-left",
  "padding-top",
  "padding-right",
  "padding-bottom",
  "padding-left",
]

/** The address in a link that is written in the words. */
export function linkIn(source: string, { anchor, head }: Selected): string | null {
  const span = linkAt(source, Math.min(anchor, head), Math.max(anchor, head))
  const value = span && attributes(source, span.from)?.all.find(({ name }) => name === "href")?.value
  return value ? value.replace(/&(?:#\d+|#x[\da-f]+|[a-z][a-z\d]*);/gi, decode) : null
}

export function addressOf(parts: Parts, { id, name }: Shown): string | null {
  if (name !== "a") return null
  const { open, attributes: changed } = parts.now(id)
  const own = changed.get("href")
  if (own !== undefined) return own
  const value = attributes(open)?.all.find(({ name }) => name === "href")?.value
  return value ? value.replace(/&(?:#\d+|#x[\da-f]+|[a-z][a-z\d]*);/gi, decode) : null
}

/** What the app has to know for its buttons. */
export function selectionOf(screen: Screen, parts: Parts, shown: Shown | null, caret: Selected | null): PageSelection {
  const none: PageSelection = {
    kind: "page",
    block: null,
    around: [],
    isText: false,
    isFixed: false,
    marks: [],
    heading: 0,
    link: null,
    picture: null,
    styles: {},
  }
  if (!shown?.element) return none
  const around: PageSelection["around"] = []
  for (let id = parts.parent(shown.id); id; id = parts.parent(id)) around.unshift({ id, name: screen.get(id)?.name ?? "" })
  const style = screen.page.defaultView?.getComputedStyle(shown.element)
  const source = shown.leaf?.source ?? ""
  const [from, to] = caret ? [Math.min(caret.anchor, caret.head), Math.max(caret.anchor, caret.head)] : [0, source.length]
  return {
    ...none,
    block: { id: shown.id, name: shown.name },
    around,
    isText: caret !== null,
    isFixed: shown.isFixed,
    marks: shown.leaf ? MARKS.filter((mark) => has(source, from, to, mark)) : [],
    heading: Number(/^h([1-6])$/.exec(shown.name)?.[1] ?? 0),
    link: (caret && linkIn(source, caret)) ?? addressOf(parts, shown),
    picture: shown.name === "img" ? { alt: shown.element.getAttribute("alt") ?? "" } : null,
    styles: Object.fromEntries(STYLES.map((name) => [name, style?.getPropertyValue(name) ?? ""])),
  }
}
