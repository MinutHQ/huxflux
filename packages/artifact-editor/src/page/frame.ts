import type { Around, Load } from "./copy.ts"
import { dress } from "./copy.ts"

/** Nothing in the page runs, and nothing can be loaded or sent: not by what is in the file, and not by what anybody puts
 * into it while it is open. */
const RULES = "default-src 'none'; style-src 'unsafe-inline'; img-src data: blob:; font-src data: blob:; media-src data: blob:"
const PAGE = `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="${RULES}"></head><body></body></html>`

/** For what only the editor has. */
const LOOKS = `
x-part { display: contents }
x-elsewhere { background: #8883; border: 1px dashed #888; box-sizing: border-box; display: inline-block; font: 13px/1.5 system-ui, sans-serif; min-height: 3em; padding: 1em }
[data-missing] { background: #8883; min-height: 3em; min-width: 3em; outline: 1px dashed #888; outline-offset: -1px }
[contenteditable=true] { outline: none; cursor: text }
[contenteditable=true]:empty { min-height: 1em }
html[data-dragging] * { cursor: grabbing !important; user-select: none !important; -webkit-user-select: none !important }
`

/** An empty page that the editor fills. */
export async function makeFrame(parent: HTMLElement): Promise<HTMLIFrameElement> {
  const frame = await open(parent, "allow-same-origin")
  if (canListen(frame)) return frame
  // Safari tells nobody what happens in a page that may not run scripts. The rules above still stop all of them.
  frame.remove()
  return open(parent, "allow-same-origin allow-scripts")
}

function open(parent: HTMLElement, allowed: string): Promise<HTMLIFrameElement> {
  const frame = document.createElement("iframe")
  frame.className = "editor-page"
  frame.title = "Page"
  frame.setAttribute("sandbox", allowed)
  frame.referrerPolicy = "no-referrer"
  const ready = new Promise<HTMLIFrameElement>((done) => frame.addEventListener("load", () => done(frame), { once: true }))
  frame.srcdoc = PAGE
  // Moving it later would load it again.
  parent.prepend(frame)
  return ready
}

function canListen(frame: HTMLIFrameElement): boolean {
  const page = frame.contentDocument
  let isHeard = false
  page?.addEventListener("editor-test", () => (isHeard = true), { once: true })
  page?.dispatchEvent(new Event("editor-test"))
  return isHeard
}

/** Gives the page its styles, and its outermost elements what they have in the file. */
export function furnish(page: Document, { styles, html, body }: Around, load: Load, loadStyle: (path: string) => string | null): void {
  for (const one of Array.from(page.head.querySelectorAll("style"))) one.remove()
  dress(page.documentElement, html, load)
  dress(page.body, body, load)
  const add = (text: string, media: string) => {
    const style = page.createElement("style")
    if (media) style.media = media
    style.textContent = text
    page.head.append(style)
  }
  for (const style of styles) {
    const text = "text" in style ? style.text : loadStyle(style.path)
    if (text !== null) add(text, style.media)
  }
  add(LOOKS, "")
}
