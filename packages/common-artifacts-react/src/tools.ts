import type { Action, PageSelection, TextSelection } from "@common-artifacts/editor"

export type ToolName =
  | "undo" | "redo" | "heading1" | "heading2" | "bold" | "italic" | "strike" | "code" | "bullet" | "ordered" | "task" | "quote"
  | "moveUp" | "moveDown" | "duplicate" | "remove"

/** A button, without a look. */
export interface Tool {
  name: ToolName
  /** In English. */
  label: string
  action: Action
  /** Missing for a button that isn't on or off. */
  isOn?: boolean
  isOff?: boolean
}

interface Shown {
  kind: string
  selection: TextSelection | PageSelection | null
  state: { canUndo: boolean; canRedo: boolean }
}

/** The buttons that fit this kind of document, in groups. Links and pictures need more than a button, so they aren't here. */
export function toolsFor({ kind, selection, state }: Shown): Tool[][] {
  const text = selection?.kind === "text" ? selection : null
  const mark = (name: "bold" | "italic" | "strike" | "code", label: string): Tool => ({ name, label, action: { name }, isOn: selection?.marks.includes(name) ?? false })
  const heading = (name: "heading1" | "heading2", level: 1 | 2): Tool => ({ name, label: `Heading ${level}`, action: { name: "heading", level }, isOn: selection?.heading === level })
  const list = (name: "bullet" | "ordered" | "task", label: string): Tool => ({ name, label, action: { name: "list", kind: name }, isOn: text?.list === name })
  const isOff = selection?.kind !== "page" || selection.block === null
  const block = (name: ToolName, label: string, action: Action): Tool => ({ name, label, action, isOff })
  return [
    [
      { name: "undo", label: "Undo", action: { name: "undo" }, isOff: !state.canUndo },
      { name: "redo", label: "Redo", action: { name: "redo" }, isOff: !state.canRedo },
    ],
    [heading("heading1", 1), heading("heading2", 2)],
    [mark("bold", "Bold"), mark("italic", "Italic"), mark("strike", "Strikethrough"), mark("code", "Code")],
    kind === "html"
      ? [
          block("moveUp", "Move up", { name: "move", to: "before" }),
          block("moveDown", "Move down", { name: "move", to: "after" }),
          block("duplicate", "Duplicate", { name: "duplicate" }),
          block("remove", "Remove", { name: "remove" }),
        ]
      : [
          list("bullet", "List"),
          list("ordered", "Numbered list"),
          list("task", "Tasks"),
          { name: "quote", label: "Quote", action: { name: "quote" }, isOn: text?.quote ?? false },
        ],
  ]
}
