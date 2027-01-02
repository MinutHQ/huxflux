/** What the editor draws over the page. The page itself never has it, so it can't change it or be changed by it. */

export interface Box {
  left: number
  top: number
  width: number
  height: number
}

export interface Mark {
  name: string
  color: string
  boxes: Box[]
  /** Where the cursor is, or `null` for somebody who has selected a whole block. */
  caret: Box | null
}

const STYLES = `
.editor-page { background: #fff; border: 0; display: block; height: 100%; width: 100% }
.editor-over { inset: 0; overflow: hidden; pointer-events: none; position: absolute }
.editor-over > * { position: absolute }
.editor-frame { border: 2px solid var(--editor-accent); border-radius: 3px; outline: none }
.editor-frame.is-text { border: 1px dashed var(--editor-accent); opacity: .6 }
.editor-handle {
  align-items: center; background: var(--editor-accent); border: 0; border-radius: 6px; color: var(--editor-background);
  cursor: grab; display: flex; font: 600 12px/1 system-ui, sans-serif; gap: 5px; height: 26px; padding: 0 8px;
  pointer-events: auto; touch-action: none; user-select: none; -webkit-user-select: none; white-space: nowrap
}
.editor-handle:focus-visible { outline: 2px solid var(--editor-text); outline-offset: 2px }
.editor-handle[aria-pressed=true] { cursor: grabbing }
.editor-drop { background: var(--editor-accent); border-radius: 2px; box-shadow: 0 0 0 1px var(--editor-background) }
.editor-person { opacity: .25 }
.editor-person.is-block { background: none !important; border: 2px solid; opacity: 1 }
.editor-person-caret { width: 2px }
.editor-person-name { border-radius: 3px; color: #fff; font: 600 11px/1.5 system-ui, sans-serif; padding: 0 5px; white-space: nowrap }
@media (pointer: coarse) { .editor-handle { height: 36px; padding: 0 12px } }
`

const HANDLE = 26

export class Overlay {
  private layer: HTMLElement
  private frame: HTMLElement
  private people: HTMLElement
  private line: HTMLElement
  readonly handle: HTMLButtonElement
  private label: HTMLElement

  constructor(parent: HTMLElement) {
    const style = document.createElement("style")
    style.textContent = STYLES
    parent.style.position = "relative"
    this.layer = document.createElement("div")
    this.layer.className = "editor-over"
    this.people = this.add("div", "")
    this.people.setAttribute("aria-hidden", "true")
    this.frame = this.add("div", "editor-frame")
    this.line = this.add("div", "editor-drop")
    this.handle = this.add("button", "editor-handle")
    this.handle.type = "button"
    this.handle.innerHTML = '<svg width="8" height="12" viewBox="0 0 8 12" fill="currentColor" aria-hidden="true"><path d="M0 0h2v2H0zM5 0h2v2H5zM0 5h2v2H0zM5 5h2v2H5zM0 10h2v2H0zM5 10h2v2H5z"/></svg>'
    this.label = this.handle.appendChild(document.createElement("span"))
    parent.append(style, this.layer)
    this.show(null, "", false)
    this.drop(null)
  }

  private add<Name extends keyof HTMLElementTagNameMap>(name: Name, className: string): HTMLElementTagNameMap[Name] {
    const made = this.layer.appendChild(document.createElement(name))
    made.className = className
    return made
  }

  show(box: Box | null, name: string, isText: boolean): void {
    this.frame.hidden = this.handle.hidden = box === null
    this.frame.style.display = this.handle.style.display = box ? "" : "none"
    if (!box) return
    this.frame.classList.toggle("is-text", isText)
    put(this.frame, { left: box.left - 3, top: box.top - 3, width: box.width + 6, height: box.height + 6 })
    this.label.textContent = name
    this.handle.setAttribute("aria-label", `Move ${name}. Drag it, or press the up or down key.`)
    const top = box.top >= HANDLE + 6 ? box.top - HANDLE - 4 : Math.min(box.top + box.height + 4, this.layer.clientHeight - HANDLE - 2)
    const left = Math.max(2, Math.min(box.left - 3, this.layer.clientWidth - this.handle.offsetWidth - 2))
    this.handle.style.left = `${left}px`
    this.handle.style.top = `${Math.max(2, top)}px`
  }

  /** Where the part would go. */
  drop(box: Box | null): void {
    this.line.style.display = box ? "" : "none"
    if (box) put(this.line, box)
  }

  showPeople(marks: Mark[]): void {
    this.people.replaceChildren()
    for (const { name, color, boxes, caret } of marks) {
      const add = (className: string, box: Partial<Box>) => {
        const made = this.people.appendChild(document.createElement("div"))
        made.className = className
        made.style.position = "absolute"
        made.style.background = color
        made.style.borderColor = color
        put(made, box)
        return made
      }
      for (const box of boxes) add(caret ? "editor-person" : "editor-person is-block", box)
      const at = caret ?? boxes[0]
      if (!at) continue
      if (caret) add("editor-person-caret", { left: caret.left - 1, top: caret.top, height: caret.height })
      add("editor-person-name", { left: at.left, top: at.top >= 18 ? at.top - 17 : at.top + at.height }).textContent = name
    }
  }
}

function put(element: HTMLElement, box: Partial<Box>): void {
  for (const side of ["left", "top", "width", "height"] as const) {
    const value = box[side]
    if (value !== undefined) element.style.setProperty(side, `${Math.max(value, side === "width" || side === "height" ? 0 : -9999)}px`)
  }
}
