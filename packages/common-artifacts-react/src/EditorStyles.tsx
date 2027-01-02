import { IconAlignCenter, IconAlignLeft, IconAlignRight, IconChevronRight } from "@tabler/icons-react"
import type { StyleName } from "@common-artifacts/editor"
import { useEffect, useState } from "react"

import type { EditorHandle } from "./useArtifactEditor.ts"

const NAMES: Record<string, string> = {
  a: "Link", body: "Page", button: "Button", div: "Box", figure: "Figure", footer: "Footer", h1: "Heading 1", h2: "Heading 2",
  h3: "Heading 3", header: "Header", img: "Picture", li: "List item", main: "Main part", nav: "Navigation", ol: "List",
  p: "Paragraph", section: "Section", svg: "Drawing", table: "Table", td: "Cell", tr: "Row", ul: "List",
}
const nameOf = (element: string) => (element === "" ? "Words" : (NAMES[element] ?? element))
const ALIGNED = [["left", IconAlignLeft], ["center", IconAlignCenter], ["right", IconAlignRight]] as const
const INSIDE: StyleName[] = ["padding-top", "padding-right", "padding-bottom", "padding-left"]

/** A colour field only takes this form. */
function hex(color = ""): string | null {
  const [red = 0, green = 0, blue = 0, alpha = 1] = color.match(/[\d.]+/g)?.map(Number) ?? [0, 0, 0, 0]
  if (alpha === 0) return null
  return `#${[red, green, blue].map((one) => Math.round(one).toString(16).padStart(2, "0")).join("")}`
}

function Colour({ label, value, onChange }: { label: string; value: string | undefined; onChange: (value: string) => void }) {
  const shown = hex(value)
  return (
    <label className="ca-field">
      {label}
      <span className="ca-colour" data-empty={shown === null}>
        <input type="color" value={shown ?? "#ffffff"} onChange={(event) => onChange(event.target.value)} />
        {shown ?? "None"}
      </span>
    </label>
  )
}

function Pixels({ label, value, min = 0, max = 400, onChange }: { label: string; value: string | undefined; min?: number; max?: number; onChange: (value: string) => void }) {
  const now = String(Math.round(Number.parseFloat(value ?? "") || 0))
  const [typed, setTyped] = useState(now)
  useEffect(() => setTyped(now), [now])
  const change = (next: string) => {
    setTyped(next)
    const number = Number(next)
    if (next !== "" && number >= min && number <= max) onChange(`${number}px`)
  }
  return (
    <label className="ca-field">
      {label}
      <span className="ca-pixels">
        <input type="number" inputMode="numeric" value={typed} min={min} max={max} onChange={(event) => change(event.target.value)} onBlur={() => setTyped(now)} />
        px
      </span>
    </label>
  )
}

/** How the selected block of a page looks. */
export function EditorStyles({ editor }: { editor: EditorHandle }) {
  const { act } = editor
  const selection = editor.selection?.kind === "page" ? editor.selection : null
  const block = selection?.block
  if (!selection || !block) return <aside className="ca-panel"><p className="ca-hint">Click something in the page to change how it looks.</p></aside>
  const { styles, around, isFixed } = selection
  const set = (...names: StyleName[]) => (value: string) => names.forEach((property) => act({ name: "style", property, value }))
  return (
    <aside className="ca-panel" aria-label="Style">
      <nav className="ca-path" aria-label="Selected">
        {around.slice(-2).map(({ id, name }) => (
          <span key={id}>
            <button type="button" onClick={() => act({ name: "select", block: id })}>{nameOf(name)}</button>
            <IconChevronRight size={12} />
          </span>
        ))}
        <strong>{nameOf(block.name)}</strong>
      </nav>
      {isFixed || block.name === "" ? (
        <p className="ca-hint">{isFixed ? "This can only be moved or removed here. An agent can change what is in it." : "Choose the block around these words to change how it looks."}</p>
      ) : (
        <div key={block.id}>
          <h3>Colour</h3>
          <Colour label="Text" value={styles.color} onChange={set("color")} />
          <Colour label="Background" value={styles["background-color"]} onChange={set("background-color")} />
          <h3>Text</h3>
          <Pixels label="Size" value={styles["font-size"]} min={8} max={200} onChange={set("font-size")} />
          <div className="ca-field">
            Align
            <span className="ca-segments" role="group" aria-label="Align">
              {ALIGNED.map(([side, Shown]) => (
                <button type="button" key={side} aria-label={side} aria-pressed={styles["text-align"] === side || (side === "left" && styles["text-align"] === "start")} onClick={() => set("text-align")(side)}>
                  <Shown size={16} stroke={1.6} />
                </button>
              ))}
            </span>
          </div>
          <h3>Space</h3>
          <Pixels label="Inside" value={styles["padding-top"]} onChange={set(...INSIDE)} />
          <Pixels label="Above" value={styles["margin-top"]} min={-200} onChange={set("margin-top")} />
          <Pixels label="Round corners" value={styles["border-radius"]} onChange={set("border-radius")} />
        </div>
      )}
    </aside>
  )
}
