import type { Action, PageSelection, StyleName } from "../src/index.ts"
import { make } from "./pane.ts"

const ALIGNED = ["left", "center", "right"] as const
const SPACES = ["padding-top", "padding-right", "padding-bottom", "padding-left"] as const

/** Colours, spacing and size of the block that is selected. */
export class StyleBar {
  private box: HTMLElement
  private fields = new Map<string, HTMLInputElement>()
  private name: HTMLElement
  private now: PageSelection["styles"] = {}

  constructor(
    parent: Element,
    private act: (action: Action) => void,
  ) {
    this.box = make("div", parent, "bar styles")
    this.box.setAttribute("role", "group")
    this.box.setAttribute("aria-label", "Style")
    this.name = make("span", this.box, "block")
    this.addColor("Text", "color")
    this.addColor("Background", "background-color")
    this.addNumber("Size", (value) => this.set("font-size", `${value}px`), 8, 200)
    this.addNumber("Inside", (value) => SPACES.forEach((side) => this.set(side, `${value}px`)), 0, 400)
    this.addNumber("Above", (value) => this.set("margin-top", `${value}px`), -200, 400)
    this.addNumber("Round", (value) => this.set("border-radius", `${value}px`), 0, 400)
    for (const side of ALIGNED) {
      const button = make("button", this.box, "", side[0]!.toUpperCase() + side.slice(1))
      button.setAttribute("aria-label", `Align ${side}`)
      button.onmousedown = (event) => event.preventDefault()
      button.onclick = () => this.set("text-align", side)
    }
  }

  private set(property: StyleName, value: string): void {
    this.act({ name: "style", property, value })
  }

  private addField(text: string, type: string): HTMLInputElement {
    const label = make("label", this.box, "field")
    label.append(text)
    const input = make("input", label)
    input.type = type
    this.fields.set(text, input)
    return input
  }

  private addColor(text: string, property: StyleName): void {
    const input = this.addField(text, "color")
    input.onchange = () => this.set(property, input.value)
  }

  private addNumber(text: string, set: (value: number) => void, min: number, max: number): void {
    const input = this.addField(text, "number")
    input.min = String(min)
    input.max = String(max)
    input.onchange = () => input.value !== "" && input.checkValidity() && set(input.valueAsNumber)
  }

  show({ block, styles, isFixed }: PageSelection): void {
    this.now = styles
    this.name.textContent = block ? `<${block.name || "text"}>` : "Click something"
    const isOff = !block || isFixed || block.name === ""
    for (const field of this.box.querySelectorAll<HTMLInputElement | HTMLButtonElement>("input, button")) field.disabled = isOff
    this.fill("Text", hex(this.now.color))
    this.fill("Background", hex(this.now["background-color"]))
    const pixels = (name: StyleName) => String(Math.round(Number.parseFloat(this.now[name] ?? "") || 0))
    this.fill("Size", pixels("font-size"))
    this.fill("Inside", pixels("padding-top"))
    this.fill("Above", pixels("margin-top"))
    this.fill("Round", pixels("border-radius"))
  }

  private fill(text: string, value: string): void {
    const field = this.fields.get(text)!
    if (document.activeElement !== field || field.type === "color") field.value = value
  }
}

/** A colour field only takes this form. */
function hex(color = ""): string {
  const parts = color.match(/[\d.]+/g)?.map(Number) ?? []
  const [red = 255, green = 255, blue = 255, alpha = 1] = parts
  if (alpha === 0) return "#ffffff"
  return `#${[red, green, blue].map((one) => Math.round(one).toString(16).padStart(2, "0")).join("")}`
}
