import type { Action } from "../messages.ts"
import { cleanText, safeUrl } from "../markdown/safe.ts"
import { canStyle, fitsAttribute } from "./allowed.ts"
import { fits } from "./fits.ts"
import type { Selected } from "./leaf.ts"
import { add, has, link, linkAt, remove, type Mark } from "./marks.ts"
import type { PageView } from "./pageView.ts"
import type { Place } from "./parts.ts"
import { applied, type Edit } from "./plan.ts"
import type { Screen, Shown } from "./screen.ts"
import { attributes, escaped } from "./source.ts"

const isMark = (name: string): name is Mark => ["bold", "italic", "strike", "code"].includes(name)

/** What the buttons of an app do. */
export function act(view: PageView, screen: Screen, action: Action): void {
  const { current: shown } = view
  if (action.name === "undo") return void view.session.undo()
  if (action.name === "redo") return void view.session.redo()
  if (action.name === "blur") return view.pick(null)
  if (action.name === "focus") return focus(view, screen)
  if (action.name === "select") return select(view, screen, action.block)
  if (!shown) return
  if (isMark(action.name)) mark(view, shown, action.name)
  else if (action.name === "link") setLink(view, shown, action.url)
  else if (action.name === "insert") insert(view, shown, action.text)
  else if (action.name === "heading") heading(view, shown, action.level)
  else change(view, screen, shown, action)
}

/** What is about a block as a whole. */
function change(view: PageView, screen: Screen, shown: Shown, action: Action): void {
  const { parts, caret } = view
  const { id } = shown
  const { parent, index } = parts.place(id)
  if (action.name === "style") {
    if (shown.isFixed || shown.name === "" || (action.value !== null && !canStyle(action.value))) return
    view.change(() => parts.setStyle(id, action.property, action.value), { changed: [id] })
    if (caret) view.pick(id, caret)
  } else if (action.name === "move") {
    const to = beside(view, shown, action.to)
    if (to) view.move(id, to)
  } else if (action.name === "remove") {
    view.change(() => parts.remove(id), { parents: [parent] })
    const next = parts.children(parent)[index] ?? parts.children(parent)[index - 1] ?? parent
    view.pick(next ?? null)
  } else if (action.name === "duplicate") {
    let made = id
    view.change(() => (made = parts.duplicate(id)), { parents: [parent] })
    view.pick(made)
  } else if (action.name === "alt") {
    const words = cleanText(action.text)
    if (shown.name === "img" && fitsAttribute(words)) view.change(() => parts.setAttribute(id, "alt", words), { changed: [id] })
  } else if (action.name === "picture") picture(view, screen, shown, action)
}

function focus(view: PageView, screen: Screen): void {
  const first = view.current ?? screen.find(screen.page.querySelector("[contenteditable=true]"))
  if (first?.leaf) view.pick(first.id, first.leaf.selected ?? { anchor: first.leaf.start, head: first.leaf.start })
}

function select(view: PageView, screen: Screen, block: string | null): void {
  const { current, parts } = view
  const id = block === "around" ? current && parts.parent(current.id) : block
  const found = id ? screen.find(screen.get(id as Shown["id"])?.element ?? null) : null
  view.pick(found?.id ?? null)
  if (found) view.overlay.handle.focus({ preventScroll: true })
}

/** The next place where it can be: past its neighbour, or out of what it is in. */
function beside(view: PageView, { id, name }: Shown, to: "before" | "after"): Place | null {
  const { parts, screen } = view
  let { parent, index } = parts.place(id)
  const seen = (one: Shown["id"] | undefined) => one !== undefined && Boolean(screen?.get(one)?.element)
  const all = parts.children(parent)
  const step = to === "before" ? -1 : 1
  for (let place = index + step; place >= 0 && place < all.length; place += step) {
    if (seen(all[place])) return { parent, index: step < 0 ? place : place + 1 }
  }
  while (parent) {
    const around: Place = parts.place(parent)
    const outer = around.parent ? (screen?.get(around.parent)?.name ?? "") : "body"
    if (fits(name, outer)) return { parent: around.parent, index: around.index + (step < 0 ? 0 : 1) }
    ;({ parent, index } = around)
  }
  return null
}

function selected(view: PageView, { leaf }: Shown): [number, number] {
  const { caret } = view
  if (caret) return [Math.min(caret.anchor, caret.head), Math.max(caret.anchor, caret.head)]
  return [leaf!.start, leaf!.end]
}

/** Where a place is after these, before or behind what comes in right there. */
function moved(place: number, edits: Edit[], isEnd: boolean): number {
  return edits.reduce((now, { from, to, insert }) => {
    if (from > place || (from === place && to === place && isEnd)) return now
    return now + insert.length - (Math.min(to, Math.max(place, from)) - from)
  }, place)
}

function mark(view: PageView, shown: Shown, name: Mark): void {
  const { leaf } = shown
  if (!leaf) return
  const [from, to] = selected(view, shown)
  const { source } = leaf
  const isOn = has(source, from, to, name)
  if (from === to) return view.expect(name, !isOn)
  const edits = isOn ? remove(source, from, to, name) : add(source, from, to, name)
  view.edit(shown, edits, { anchor: moved(from, edits, false), head: moved(to, edits, true) })
}

function setLink(view: PageView, shown: Shown, address: string): void {
  const url = address.trim() === "" ? "" : safeUrl(cleanText(address))
  if (url === null || !fitsAttribute(url)) return
  if (shown.name === "a") return view.change(() => view.parts.setAttribute(shown.id, "href", url || null), { changed: [shown.id] })
  const { leaf } = shown
  if (!leaf) return
  let [from, to] = selected(view, shown)
  // A link can't be in another one.
  const old = url !== "" && !linkAt(leaf.source, from, to) ? remove(leaf.source, from, to, "link") : []
  const source = applied(leaf.source, old)
  ;[from, to] = [moved(from, old, false), moved(to, old, true)]
  if (old.length > 0) view.edit(shown, old)
  const edits = link(source, from, to, url)
  view.edit(shown, edits, { anchor: moved(from, edits, false), head: moved(to, edits, true) })
}

function insert(view: PageView, shown: Shown, text: string): void {
  if (!shown.leaf) return
  const [, to] = selected(view, shown)
  const words = escaped(cleanText(text))
  view.edit(shown, [{ from: to, to, insert: words }], { anchor: to + words.length, head: to + words.length } satisfies Selected)
}

function heading(view: PageView, shown: Shown, level: number): void {
  const { caret } = view
  const name = level === 0 || shown.name === `h${level}` ? "p" : `h${level}`
  if (!/^(p|h[1-6]|div)$/.test(shown.name) || !shown.leaf || shown.name === name) return
  view.change(() => view.parts.rename(shown.id, name), { changed: [shown.id] })
  view.pick(shown.id, caret)
}

function picture(view: PageView, screen: Screen, shown: Shown, { url, alt }: { url: string; alt?: string }): void {
  const { parts } = view
  const isData = /^data:image\//i.test(url)
  const address = isData ? url : safeUrl(url)
  if (address === null || !fitsAttribute(address) || !fitsAttribute(cleanText(alt ?? ""))) return
  if (shown.name === "img") {
    const hasOthers = attributes(parts.now(shown.id).open)?.all.some(({ name }) => name === "srcset")
    return view.change(
      () => {
        parts.setAttribute(shown.id, "src", address)
        if (hasOthers) parts.setAttribute(shown.id, "srcset", null)
        if (alt !== undefined) parts.setAttribute(shown.id, "alt", cleanText(alt))
      },
      { changed: [shown.id] },
    )
  }
  let place = parts.place(shown.id)
  while (place.parent && !fits("img", screen.get(place.parent)?.name ?? "")) place = parts.place(place.parent)
  const words = escaped(cleanText(alt ?? "")).replaceAll('"', "&quot;")
  const open = `<img src="${address.replaceAll('"', "%22")}" alt="${words}" style="max-width: 100%">`
  let made: Shown["id"] | null = null
  view.change(() => (made = parts.create({ parent: place.parent, index: place.index + 1 }, { before: "\n", open })), { parents: [place.parent] })
  view.pick(made)
}
