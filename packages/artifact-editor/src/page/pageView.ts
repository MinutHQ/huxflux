import type { Delta, LoroEventBatch, TreeID } from "loro-crdt/base64"

import { arrive, arriveWhole } from "../arriving.ts"
import type { Action, PageSelection, Person } from "../messages.ts"
import type { Session } from "../session.ts"
import { act } from "./actions.ts"
import { around } from "./copy.ts"
import { Dragging } from "./drag.ts"
import { furnish, makeFrame } from "./frame.ts"
import type { Selected } from "./leaf.ts"
import type { Mark } from "./marks.ts"
import { Overlay } from "./overlay.ts"
import { Parts, type Place } from "./parts.ts"
import { cursorOf, marksOf } from "./people.ts"
import type { Edit } from "./plan.ts"
import { Screen, type Shown } from "./screen.ts"
import { selectionOf } from "./selected.ts"
import { Typing } from "./typing.ts"

export interface PageHost {
  selected(selection: PageSelection): void
  follow(url: string): void
  load(path: string): void
  opened(page: { hasScripts: boolean; isEmpty: boolean }): void
}

/** A page of HTML as a browser shows it, without its scripts. */
export class PageView {
  readonly parts: Parts
  readonly overlay: Overlay
  screen: Screen | null = null
  private frame: HTMLIFrameElement | null = null
  private dragging: Dragging | null = null
  private picked: TreeID | null = null
  /** What the next letters get, after a button without selected words. */
  private expected: { marks: Map<Mark, boolean>; place: string } | null = null
  private files = new Map<string, string | null>()
  private people: Person[] = []
  private willDraw = false
  private isEnded = false
  private hadFocus = false
  private sizes = new ResizeObserver(() => this.draw())

  constructor(
    private parent: HTMLElement,
    readonly session: Session,
    readonly host: PageHost,
    private isLocked: boolean,
  ) {
    this.parts = new Parts(session.doc)
    this.overlay = new Overlay(parent)
    void this.begin()
  }

  private async begin(): Promise<void> {
    const frame = await makeFrame(this.parent)
    const page = frame.contentDocument
    if (this.isEnded || !page) return frame.remove()
    this.frame = frame
    const screen = new Screen(page, this.parts, (path) => this.load(path))
    screen.isLocked = this.isLocked
    this.screen = screen
    const about = this.furnish()
    screen.all()
    const typing = new Typing(this, screen)
    typing.listen()
    this.listen(page)
    const current = () => this.current
    this.dragging = new Dragging({ parts: this.parts, screen, overlay: this.overlay, current, move: (id, place) => this.move(id, place) })
    const hasScripts = about.hasScripts || /<script/i.test(this.parts.around("tail")) || this.parts.children(undefined).some((id) => /<script/i.test(this.parts.now(id).fixed ?? ""))
    const isEmpty = !page.body.textContent?.trim() && !page.body.querySelector("img, svg, video, canvas")
    this.host.opened({ hasScripts, isEmpty })
    this.draw()
  }

  private furnish() {
    const about = around(this.parts.around("head"))
    if (this.screen) furnish(this.screen.page, about, (path) => this.load(path), (path) => this.loadStyle(path))
    return about
  }

  private listen(page: Document): void {
    const draw = () => this.draw()
    page.addEventListener("selectionchange", () => {
      if (this.caret) this.picked = null
      draw()
    })
    page.addEventListener("scroll", draw, { capture: true, passive: true })
    page.addEventListener("load", draw, { capture: true })
    page.addEventListener("focusin", () => (this.hadFocus = true))
    this.sizes.observe(page.documentElement)
    this.sizes.observe(page.body)
    this.overlay.handle.addEventListener("keydown", (event) => this.pressed(event))
  }

  /** Files of the artifact come later. Then the page is shown again with them. */
  private load(path: string): string | null {
    const isOwn = path !== "" && !/^([a-z][a-z0-9+.-]*:|\/\/|#)/i.test(path)
    if (!isOwn) return null
    if (!this.files.has(path)) {
      this.files.set(path, null)
      this.host.load(path)
    }
    return this.files.get(path) ?? null
  }

  private loadStyle(path: string): string | null {
    const url = this.load(path)
    const [, base64, data] = /^data:[^,]*?(;base64)?,(.*)$/s.exec(url ?? "") ?? []
    if (data === undefined) return null
    if (!base64) return decodeURIComponent(data)
    return new TextDecoder().decode(Uint8Array.from(atob(data), (letter) => letter.charCodeAt(0)))
  }

  loaded(path: string, url: string | null): void {
    if (!url?.startsWith("data:") || !this.screen) return
    this.files.set(path, url)
    this.furnish()
    const { current, caret } = this
    this.screen.all()
    this.pick(current?.id ?? null, caret)
  }

  /** The block with the cursor, and where that is in its words. */
  get caret(): Selected | null {
    const { screen } = this
    const node = screen?.page.getSelection()?.focusNode ?? null
    return screen?.find(node)?.leaf?.selected ?? null
  }

  get current(): Shown | null {
    const { screen, picked } = this
    if (!screen) return null
    if (picked) return screen.get(picked) ?? null
    const shown = screen.find(screen.page.getSelection()?.focusNode ?? null)
    return shown?.leaf ? shown : null
  }

  /** Selects a whole block, or a place in its words. */
  pick(id: TreeID | null, caret: Selected | null = null): void {
    const shown = id ? this.screen?.get(id) : undefined
    const selection = this.screen?.page.getSelection()
    this.picked = shown && !caret ? shown.id : null
    if (shown?.leaf && caret) {
      shown.element?.focus({ preventScroll: true })
      shown.leaf.select(caret)
      shown.element?.scrollIntoView({ block: "nearest" })
    } else {
      // Or the browser puts the cursor back when its window comes to the front again.
      ;(this.screen?.page.activeElement as HTMLElement | null)?.blur()
      selection?.removeAllRanges()
    }
    this.draw()
  }

  expect(mark: Mark, isOn: boolean): void {
    const place = this.where
    const marks = this.expected?.place === place ? this.expected.marks : new Map<Mark, boolean>()
    marks.set(mark, isOn)
    this.expected = { marks, place }
  }

  private get where(): string {
    return JSON.stringify([this.current?.id, this.caret])
  }

  takeExpected(): Map<Mark, boolean> | null {
    const { expected } = this
    this.expected = null
    return expected?.place === this.where ? expected.marks : null
  }

  /** The user changes the words of a block. Without `caret`, the cursor is where it has to be already. */
  edit({ id, leaf }: Shown, edits: Edit[], caret?: Selected): void {
    const { text } = this.parts.now(id)
    if (!text || !leaf || this.isLocked) return
    this.parts.edit(text, edits)
    this.session.commit()
    leaf.show(text.toString())
    if (caret && !leaf.isHeld) leaf.select(caret)
    this.draw()
  }

  /** The user changes the parts. `parents` have others in them now, and `changed` look different. */
  change(work: () => void, { parents = [], changed = [] }: { parents?: Array<TreeID | undefined>; changed?: TreeID[] }): void {
    if (this.isLocked) return
    work()
    this.session.commit()
    for (const parent of new Set(parents)) this.screen?.arrange(parent)
    for (const id of changed) this.screen?.change(id)
    this.draw()
  }

  move(id: TreeID, place: Place): void {
    const from = this.parts.place(id)
    const isSame = from.parent === place.parent && (from.index === place.index || from.index + 1 === place.index)
    if (isSame) return
    const { caret } = this
    this.change(() => this.parts.move(id, place), { parents: [from.parent, place.parent] })
    this.pick(id, caret)
  }

  act(action: Action): void {
    if (this.screen) act(this, this.screen, action)
  }

  /** Keys that are about the block and not about its words. */
  pressed(event: KeyboardEvent): void {
    const isWhole = event.currentTarget === this.overlay.handle
    const { key, altKey } = event
    const does: Partial<Record<string, Action>> = {
      ArrowUp: { name: "move", to: "before" },
      ArrowDown: { name: "move", to: "after" },
      ...(isWhole || this.picked ? { Delete: { name: "remove" }, Backspace: { name: "remove" } } : {}),
    }
    if (key === "Escape") {
      if (this.dragging?.isDragging) this.dragging.cancel()
      else this.act({ name: "select", block: this.picked ? "around" : (this.current?.id ?? null) })
      return event.preventDefault()
    }
    const action = does[key]
    if (!action || (!altKey && key.startsWith("Arrow") && !isWhole)) return
    event.preventDefault()
    this.act(action)
    if (isWhole) this.overlay.handle.focus()
  }

  /** What others did, or what was taken back. */
  changed(event: LoroEventBatch, agent: string | null): void {
    const { screen } = this
    if (!screen) return
    const { current, caret, picked } = this
    const parents = new Set<TreeID | undefined>()
    const changed = new Set<TreeID>()
    const words = new Map<TreeID, Delta<string>[]>()
    let isAround = false
    for (const { target, diff } of event.events) {
      if (diff.type === "tree") {
        for (const one of diff.diff) {
          if (one.action !== "delete") parents.add(one.parent)
          if (one.action !== "create") parents.add(one.oldParent)
        }
      } else if (diff.type === "map") {
        const id = /^cid:(\d+@\d+):Map$/.exec(target)?.[1]
        if (id) changed.add(id as TreeID)
        else isAround = true
      } else if (diff.type === "text") {
        const id = screen.idOfText(target)
        if (id) words.set(id, diff.diff as Delta<string>[])
      }
    }
    if (isAround) this.furnish()
    const made = Array.from(parents, (parent) => screen.arrange(parent)).flat()
    for (const id of changed) screen.change(id)
    for (const [id, delta] of words) this.follow(id, delta)
    if (agent) {
      made.forEach(arriveWhole)
      arrive(Array.from(words, ([id, delta]) => this.added(id, delta)).flat(), agent)
    }
    const isOwn = event.by === "local"
    const last = Array.from(words).at(-1)
    if (isOwn && last && screen.get(last[0])?.leaf) this.pick(last[0], endOf(last[1]))
    else if (current && screen.get(current.id)) {
      const delta = words.get(current.id)
      const move = delta ? mover(delta) : (place: number) => place
      if (caret && !current.leaf?.isHeld) screen.get(current.id)?.leaf?.select({ anchor: move(caret.anchor), head: move(caret.head) })
      else if (picked) this.picked = picked
    } else this.picked = null
    this.draw()
  }

  /** Where the new words of a block are on the screen. */
  private added(id: TreeID, delta: Delta<string>[]): Range[] {
    const leaf = this.screen?.get(id)?.leaf
    if (!leaf || leaf.isHeld) return []
    let at = 0
    return delta.flatMap(({ retain, insert }) => {
      const from = at
      at += retain ?? insert?.length ?? 0
      return insert === undefined ? [] : [leaf.range({ anchor: from, head: at })]
    })
  }

  private follow(id: TreeID, delta: Delta<string>[]): void {
    const leaf = this.screen?.get(id)?.leaf
    const { text } = this.parts.now(id)
    if (!leaf || !text) return
    if (leaf.isHeld) leaf.shift(mover(delta))
    leaf.show(text.toString())
  }

  showPeople(people: Person[]): void {
    this.people = people
    this.draw()
  }

  /** Once for everything that happens before the screen is shown again. */
  draw(): void {
    if (this.willDraw || this.isEnded) return
    this.willDraw = true
    requestAnimationFrame(() => {
      this.willDraw = false
      const { screen } = this
      if (!screen || this.isEnded) return
      const { current } = this
      const caret = this.picked ? null : this.caret
      const box = current?.element?.getBoundingClientRect() ?? null
      this.overlay.show(this.isLocked ? null : box, current?.name || "text", !this.picked)
      this.overlay.showPeople(marksOf(this.session, screen, this.people))
      this.host.selected(selectionOf(screen, this.parts, current, caret))
      if (this.hadFocus || this.picked) this.session.point(current ? cursorOf(this.parts, current.id, caret) : null)
    })
  }

  lock(isLocked: boolean): void {
    this.isLocked = isLocked
    this.screen?.lock(isLocked)
    this.draw()
  }

  measure(): void {
    this.draw()
  }

  end(): void {
    this.isEnded = true
    this.sizes.disconnect()
    this.frame?.remove()
  }
}

/** Where a place is after this. */
function mover(delta: Delta<string>[]): (place: number) => number {
  return (place) => {
    let [old, now] = [0, place]
    for (const { retain, delete: gone, insert } of delta) {
      if (old > place || (insert !== undefined && old === place)) break
      if (insert !== undefined) now += insert.length
      else if (gone !== undefined) {
        now -= Math.min(gone, place - old)
        old += gone
      } else old += retain ?? 0
    }
    return now
  }
}

/** Where the last change ends. */
function endOf(delta: Delta<string>[]): Selected {
  let [now, end] = [0, 0]
  for (const { retain, delete: gone, insert } of delta) {
    now += retain ?? insert?.length ?? 0
    if (insert !== undefined || gone !== undefined) end = now
  }
  return { anchor: end, head: end }
}
