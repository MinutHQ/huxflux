/** Makes what the editor shows out of what is in the file. The page can be a stranger's, so nothing that runs, loads or
 * leads somewhere gets through. The frame around it would stop that too. */

/** Animations could change an address later. */
const GONE = new Set("script noscript template base link meta title head frame frameset param noembed noframes set animate animatetransform animatemotion".split(" "))
/** Something from elsewhere. Only its place is shown. */
const ELSEWHERE = new Set(["iframe", "object", "embed"])
const DROPPED = new Set(
  "srcdoc ping formaction action nonce autofocus contenteditable target name is slot popover popovertarget commandfor draggable tabindex accesskey http-equiv manifest archive code codebase classid data background longdesc cite".split(" "),
)
const SOURCES = new Set(["src", "srcset", "poster"])
const DEEPEST = 300

export type Load = (path: string) => string | null

const inert = document.implementation.createHTMLDocument("")
const reader = inert.createElement("template")

/** The elements in a piece of source. It is in a document that runs and loads nothing. */
function parsed(source: string): DocumentFragment {
  reader.innerHTML = source
  return reader.content
}

const known = new Map<string, string>()

/** What `&amp;` and the like stand for. */
export function decode(entity: string): string {
  let letters = known.get(entity)
  if (letters === undefined) {
    letters = parsed(entity).textContent ?? entity
    if (known.size < 5000) known.set(entity, letters)
  }
  return letters
}

const isPicture = (url: string) => /^data:(image|font|audio|video)\//i.test(url.trim())

export function setAttribute(element: Element, name: string, value: string, load: Load): void {
  const low = name.toLowerCase()
  if (low.startsWith("on") || DROPPED.has(low)) return
  let shown = value
  if (low === "href" || low.endsWith(":href")) {
    const isOwn = element.namespaceURI?.endsWith("svg") && value.startsWith("#")
    shown = isOwn ? value : "#"
  } else if (SOURCES.has(low)) {
    const found = isPicture(value) ? value : low === "srcset" ? null : load(value)
    if (found === null || !isPicture(found)) return element.setAttribute("data-missing", "")
    shown = found
    element.removeAttribute("data-missing")
  }
  try {
    element.setAttribute(name, shown)
  } catch {
    // A name that a file can have and a script can't give.
  }
}

/** Gives an element the attributes of this start tag, and takes away all others. */
export function dress(element: Element, open: string, load: Load): void {
  for (const { name } of Array.from(element.attributes)) element.removeAttribute(name)
  const from = parsed(open).firstElementChild
  for (const { name, value } of Array.from(from?.attributes ?? [])) setAttribute(element, name, value, load)
}

/** An element with the name and attributes of a start tag, without what is in it. */
export function made(frame: Document, open: string, name: string, load: Load): HTMLElement {
  const isHidden = GONE.has(name) || ELSEWHERE.has(name) || !/^[a-z][a-z0-9-]*$/.test(name)
  const element = frame.createElement(isHidden ? "x-part" : name)
  dress(element, open, load)
  return element
}

/** Everything in a piece of source, such as a drawing. */
export function copied(frame: Document, source: string, load: Load): Node[] {
  return Array.from(parsed(source).childNodes, (node) => copy(frame, node, load, 0)).filter((node) => node !== null)
}

function copy(frame: Document, from: Node, load: Load, depth: number): Node | null {
  if (from.nodeType === Node.TEXT_NODE) return frame.createTextNode(from.textContent ?? "")
  if (from.nodeType !== Node.ELEMENT_NODE || depth > DEEPEST) return null
  const element = from as Element
  const name = element.localName.toLowerCase()
  if (GONE.has(name)) return null
  if (ELSEWHERE.has(name)) return elsewhere(frame, element)
  let to: Element
  try {
    to = frame.createElementNS(element.namespaceURI, element.localName)
  } catch {
    return null
  }
  for (const { name, value } of Array.from(element.attributes)) setAttribute(to, name, value, load)
  for (const child of Array.from(element.childNodes)) {
    const made = copy(frame, child, load, depth + 1)
    if (made) to.append(made)
  }
  return to
}

function elsewhere(frame: Document, from: Element): HTMLElement {
  const box = frame.createElement("x-elsewhere")
  const source = from.getAttribute("src") ?? from.getAttribute("data") ?? ""
  box.textContent = `Shown when nobody edits: ${/^https?:\/\/([^/?#]+)/.exec(source)?.[1] ?? from.localName}`
  const styles: Array<[string, string | null]> = [
    ["width", from.getAttribute("width")],
    ["height", from.getAttribute("height")],
  ]
  for (const [name, value] of styles) if (value && /^\d+%?$/.test(value)) box.style.setProperty(name, value.endsWith("%") ? value : `${value}px`)
  return box
}

/** The styles of the page, and what its outermost elements have. */
export interface Around {
  styles: Array<{ media: string; text: string } | { media: string; path: string }>
  html: string
  body: string
  /** It has scripts, which don't run now. */
  hasScripts: boolean
}

export function around(head: string): Around {
  const page = new DOMParser().parseFromString(head, "text/html")
  const styles: Around["styles"] = []
  for (const one of Array.from(page.querySelectorAll("style, link[rel~=stylesheet i]"))) {
    const media = one.getAttribute("media") ?? ""
    if (one.localName === "style") styles.push({ media, text: one.textContent ?? "" })
    else styles.push({ media, path: one.getAttribute("href") ?? "" })
  }
  const open = (name: string) => attributesOf(page.querySelector(name))
  return { styles, html: open("html"), body: open("body"), hasScripts: page.scripts.length > 0 }
}

/** As a tag of a plain element, because the others can't be read alone. */
function attributesOf(from: Element | null): string {
  const element = inert.createElement("div")
  for (const { name, value } of Array.from(from?.attributes ?? [])) {
    try {
      element.setAttribute(name, value)
    } catch {
      continue
    }
  }
  return element.outerHTML.replace(/<\/div>$/, "")
}
