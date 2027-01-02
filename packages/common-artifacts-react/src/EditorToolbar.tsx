import { pictureAddress } from "@common-artifacts/editor"
import {
  IconArrowBackUp, IconArrowDown, IconArrowForwardUp, IconArrowUp, IconBlockquote, IconBold, IconCode, IconCopy, IconH1,
  IconH2, IconItalic, IconLink, IconList, IconListCheck, IconListNumbers, IconPhoto, IconStrikethrough, IconTrash,
  type Icon,
} from "@tabler/icons-react"
import { useRef, useState, type MouseEvent, type ReactNode } from "react"

import { toolsFor, type ToolName } from "./tools.ts"
import type { EditorHandle } from "./useArtifactEditor.ts"

const ICONS: Record<ToolName, Icon> = {
  undo: IconArrowBackUp, redo: IconArrowForwardUp, heading1: IconH1, heading2: IconH2, bold: IconBold, italic: IconItalic,
  strike: IconStrikethrough, code: IconCode, bullet: IconList, ordered: IconListNumbers, task: IconListCheck, quote: IconBlockquote,
  moveUp: IconArrowUp, moveDown: IconArrowDown, duplicate: IconCopy, remove: IconTrash,
}

/** So that the editor keeps its selection, and a phone its keyboard. */
const keepFocus = (event: MouseEvent) => event.preventDefault()

function LinkButton({ editor: { selection, act } }: { editor: EditorHandle }) {
  const [url, setUrl] = useState<string | null>(null)
  const finish = (link: string | null) => {
    setUrl(null)
    if (link !== null) act({ name: "link", url: link.trim() })
    act({ name: "focus" })
  }
  return (
    <div className="ca-popover-place">
      <button type="button" className="ca-icon" aria-label="Link" title="Link" aria-pressed={Boolean(selection?.link)} aria-expanded={url !== null} onMouseDown={keepFocus} onClick={() => setUrl(url === null ? (selection?.link ?? "") : null)}>
        <IconLink size={17} stroke={1.6} />
      </button>
      {url !== null && (
        <form
          className="ca-popover"
          onSubmit={(event) => {
            event.preventDefault()
            finish(url)
          }}
          onKeyDown={(event) => event.key === "Escape" && finish(null)}
        >
          <input autoFocus type="text" inputMode="url" placeholder="https://" aria-label="Address of the link" value={url} onChange={(event) => setUrl(event.target.value)} />
          <button type="submit" className="ca-primary">{url.trim() === "" && selection?.link ? "Remove" : "Set"}</button>
        </form>
      )}
    </div>
  )
}

function PictureButton({ editor: { selection, act } }: { editor: EditorHandle }) {
  const input = useRef<HTMLInputElement>(null)
  const choose = async (file: File | undefined) => {
    if (file) act({ name: "picture", url: await pictureAddress(file), alt: "" })
  }
  return (
    <>
      <button type="button" className="ca-icon" aria-label="Picture" title="Picture" disabled={selection?.kind !== "page" || selection.block === null} onMouseDown={keepFocus} onClick={() => input.current?.click()}>
        <IconPhoto size={17} stroke={1.6} />
      </button>
      <input
        ref={input} type="file" accept="image/*" hidden
        onChange={(event) => {
          void choose(event.target.files?.[0])
          // Otherwise the same picture can't be chosen twice.
          event.target.value = ""
        }}
      />
    </>
  )
}

/** `children` come last, for buttons of your own. */
export function EditorToolbar({ editor, kind, children }: { editor: EditorHandle; kind: string; children?: ReactNode }) {
  return (
    <div className="ca-toolbar" role="toolbar" aria-label="Editing">
      {toolsFor({ kind, ...editor }).map((group) => (
        <div className="ca-group" key={group[0]?.name}>
          {group.map(({ name, label, action, isOn, isOff }) => {
            const Shown = ICONS[name]
            return (
              <button type="button" key={name} className="ca-icon" aria-label={label} title={label} aria-pressed={isOn} disabled={isOff} onMouseDown={keepFocus} onClick={() => editor.act(action)}>
                <Shown size={17} stroke={1.6} />
              </button>
            )
          })}
        </div>
      ))}
      <div className="ca-group">
        <LinkButton editor={editor} />
        {kind === "html" && <PictureButton editor={editor} />}
      </div>
      {children}
    </div>
  )
}
