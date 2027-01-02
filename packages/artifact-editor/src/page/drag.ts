import type { TreeID } from "loro-crdt/base64"

import { fits } from "./fits.ts"
import type { Box, Overlay } from "./overlay.ts"
import type { Parts, Place } from "./parts.ts"
import type { Screen, Shown } from "./screen.ts"

/** So close to the edge of a block, it is about the block and not about what is in it. */
const EDGE = 6
const SCROLL_AT = 48
const STARTS_AFTER = 4

interface DragHost {
  parts: Parts
  screen: Screen
  overlay: Overlay
  current(): Shown | null
  move(id: TreeID, place: Place): void
}

/** Moves a block with its handle, with a mouse, a finger or a pen. */
export class Dragging {
  private from: { x: number; y: number } | null = null
  private isOn = false
  private place: Place | null = null
  private timer = 0

  constructor(private host: DragHost) {
    const { handle } = host.overlay
    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return
      this.from = { x: event.clientX, y: event.clientY }
      handle.setPointerCapture(event.pointerId)
      // The cursor stays in the text.
      event.preventDefault()
    })
    handle.addEventListener("pointermove", (event) => this.go(event))
    handle.addEventListener("pointerup", () => this.finish(true))
    handle.addEventListener("pointercancel", () => this.finish(false))
  }

  get isDragging(): boolean {
    return this.isOn
  }

  cancel(): void {
    this.finish(false)
  }

  private go(event: PointerEvent): void {
    if (!this.from) return
    const isFar = Math.hypot(event.clientX - this.from.x, event.clientY - this.from.y) > STARTS_AFTER
    if (!this.isOn && !isFar) return
    this.isOn = true
    this.host.overlay.handle.setAttribute("aria-pressed", "true")
    const { page } = this.host.screen
    page.documentElement.setAttribute("data-dragging", "")
    const box = page.defaultView!.frameElement!.getBoundingClientRect()
    const [x, y] = [event.clientX - box.left, event.clientY - box.top]
    this.look(x, y)
    this.scroll(x, y, box.height)
  }

  private look(x: number, y: number): void {
    const found = this.find(x, y)
    this.place = found?.place ?? null
    this.host.overlay.drop(found?.line ?? null)
  }

  private scroll(x: number, y: number, height: number): void {
    cancelAnimationFrame(this.timer)
    const speed = y < SCROLL_AT ? y - SCROLL_AT : y > height - SCROLL_AT ? y - height + SCROLL_AT : 0
    if (speed === 0) return
    const step = () => {
      this.host.screen.page.defaultView?.scrollBy(0, speed / 4)
      this.look(x, y)
      this.timer = requestAnimationFrame(step)
    }
    this.timer = requestAnimationFrame(step)
  }

  private finish(isDone: boolean): void {
    cancelAnimationFrame(this.timer)
    const { overlay, screen } = this.host
    const moved = this.host.current()
    overlay.drop(null)
    overlay.handle.setAttribute("aria-pressed", "false")
    screen.page.documentElement.removeAttribute("data-dragging")
    if (isDone && this.isOn && this.place && moved) this.host.move(moved.id, this.place)
    this.from = this.place = null
    this.isOn = false
  }

  private find(x: number, y: number): { place: Place; line: Box } | null {
    const { screen, parts } = this.host
    const moved = this.host.current()
    if (!moved?.element) return null
    const at = screen.page.elementFromPoint(x, y)
    const nameOf = (id: TreeID | undefined) => (id ? (screen.get(id)?.name ?? "") : "body")
    const canGo = (to: TreeID | undefined) => to === parts.parent(moved.id) || fits(moved.name, nameOf(to))
    let found = screen.find(at)
    // Beside the page, or below everything.
    if (!found) return canGo(undefined) ? this.beside(undefined, moved, x, y) : null
    if (moved.element.contains(found.element)) return null
    let best: Shown | null = null
    const isHolder = !found.leaf && !found.isFixed && canGo(found.id) && found.element!.childElementCount > 0
    if (isHolder && !isNearEdge(found.element!, y)) return this.beside(found.id, moved, x, y)
    for (let one: Shown | null = found; one; one = screen.find(one.element!.parentNode)) {
      if (canGo(parts.parent(one.id)) && (!best || isNearEdge(one.element!, y))) best = one
    }
    found = best
    return found ? this.at(found, x, y) : null
  }

  /** In the space between what an element has in it. */
  private beside(parent: TreeID | undefined, moved: Shown, x: number, y: number): { place: Place; line: Box } | null {
    const { screen, parts } = this.host
    let nearest: { shown: Shown; distance: number } | null = null
    for (const id of parts.children(parent)) {
      const shown = screen.get(id)
      if (!shown?.element || shown === moved) continue
      const box = shown.element.getBoundingClientRect()
      const distance = Math.hypot(Math.max(box.left - x, 0, x - box.right), Math.max(box.top - y, 0, y - box.bottom))
      if (!nearest || distance < nearest.distance) nearest = { shown, distance }
    }
    return nearest && this.at(nearest.shown, x, y)
  }

  private at({ id, element }: Shown, x: number, y: number): { place: Place; line: Box } {
    const box = element!.getBoundingClientRect()
    const isRow = isInRow(element!)
    const isAfter = isRow ? x > box.left + box.width / 2 : y > box.top + box.height / 2
    const { parent, index } = this.host.parts.place(id)
    const line = isRow
      ? { left: (isAfter ? box.right : box.left) - 2, top: box.top, width: 4, height: box.height }
      : { left: box.left, top: (isAfter ? box.bottom : box.top) - 2, width: box.width, height: 4 }
    return { place: { parent, index: index + (isAfter ? 1 : 0) }, line }
  }
}

function isNearEdge(element: HTMLElement, y: number): boolean {
  const box = element.getBoundingClientRect()
  return y - box.top < EDGE || box.bottom - y < EDGE
}

/** Whether others like it are beside it and not below it. */
function isInRow(element: HTMLElement): boolean {
  const box = element.getBoundingClientRect()
  const other = (element.nextElementSibling ?? element.previousElementSibling)?.getBoundingClientRect()
  if (!other || other.width === 0) return false
  return other.top < box.bottom - 2 && box.top < other.bottom - 2
}
