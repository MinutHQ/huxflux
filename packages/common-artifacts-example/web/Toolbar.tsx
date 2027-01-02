import {
  IconArrowBackUp, IconArrowDown, IconArrowForwardUp, IconArrowUp, IconBlockquote, IconBold, IconCode, IconCopy, IconH1,
  IconH2, IconItalic, IconLink, IconList, IconListCheck, IconListNumbers, IconPhoto, IconStrikethrough, IconTrash,
  type Icon,
} from "@tabler/icons-react"
import { pictureAddress, type Action, type PageSelection, type TextSelection } from "@common-artifacts/editor"
import { useRef, useState } from "react"

interface Props {
  isPage: boolean
  selection: TextSelection | PageSelection | null
  canUndo: boolean
  canRedo: boolean
  act: (action: Action) => void
}

interface Item {
  icon: Icon
  label: string
  action: Action
  isOn?: boolean | undefined
  isOff?: boolean
}

const text = (selection: Props["selection"]) => (selection?.kind === "text" ? selection : null)

function groupsOf({ isPage, selection, canUndo, canRedo }: Props): Item[][] {
  const mark = (icon: Icon, label: string, name: "bold" | "italic" | "strike" | "code"): Item => ({ icon, label, action: { name }, isOn: selection?.marks.includes(name) })
  const heading = (icon: Icon, level: 1 | 2): Item => ({ icon, label: `Heading ${level}`, action: { name: "heading", level }, isOn: selection?.heading === level })
  const list = (icon: Icon, label: string, kind: "bullet" | "ordered" | "task"): Item => ({ icon, label, action: { name: "list", kind }, isOn: text(selection)?.list === kind })
  const isOff = selection?.kind !== "page" || selection.block === null
  return [
    [
      { icon: IconArrowBackUp, label: "Undo", action: { name: "undo" }, isOff: !canUndo },
      { icon: IconArrowForwardUp, label: "Redo", action: { name: "redo" }, isOff: !canRedo },
    ],
    [heading(IconH1, 1), heading(IconH2, 2)],
    [mark(IconBold, "Bold", "bold"), mark(IconItalic, "Italic", "italic"), mark(IconStrikethrough, "Strikethrough", "strike"), mark(IconCode, "Code", "code")],
    isPage
      ? [
          { icon: IconArrowUp, label: "Move up", action: { name: "move", to: "before" }, isOff },
          { icon: IconArrowDown, label: "Move down", action: { name: "move", to: "after" }, isOff },
          { icon: IconCopy, label: "Duplicate", action: { name: "duplicate" }, isOff },
          { icon: IconTrash, label: "Remove", action: { name: "remove" }, isOff },
        ]
      : [
          list(IconList, "List", "bullet"),
          list(IconListNumbers, "Numbered list", "ordered"),
          list(IconListCheck, "Tasks", "task"),
          { icon: IconBlockquote, label: "Quote", action: { name: "quote" }, isOn: text(selection)?.quote },
        ],
  ]
}

/** So that the editor keeps its selection, and a phone its keyboard. */
const keepFocus = (event: React.MouseEvent) => event.preventDefault()

function LinkButton({ selection, act }: Pick<Props, "selection" | "act">) {
  const [url, setUrl] = useState<string | null>(null)
  const finish = (link: string | null) => {
    setUrl(null)
    if (link !== null) act({ name: "link", url: link.trim() })
    act({ name: "focus" })
  }
  return (
    <div className="popover-place">
      <button className="icon" aria-label="Link" title="Link" aria-pressed={Boolean(selection?.link)} aria-expanded={url !== null} onMouseDown={keepFocus} onClick={() => setUrl(url === null ? (selection?.link ?? "") : null)}>
        <IconLink size={17} stroke={1.6} />
      </button>
      {url !== null && (
        <form
          className="popover"
          onSubmit={(event) => {
            event.preventDefault()
            finish(url)
          }}
          onKeyDown={(event) => event.key === "Escape" && finish(null)}
        >
          <input autoFocus type="text" inputMode="url" placeholder="https://" aria-label="Address of the link" value={url} onChange={(event) => setUrl(event.target.value)} />
          <button type="submit" className="primary">{url.trim() === "" && selection?.link ? "Remove" : "Set"}</button>
        </form>
      )}
    </div>
  )
}

function PictureButton({ isOff, act }: { isOff: boolean; act: Props["act"] }) {
  const input = useRef<HTMLInputElement>(null)
  const choose = async (file: File | undefined) => {
    if (file) act({ name: "picture", url: await pictureAddress(file), alt: "" })
  }
  return (
    <>
      <button className="icon" aria-label="Picture" title="Picture" disabled={isOff} onMouseDown={keepFocus} onClick={() => input.current?.click()}>
        <IconPhoto size={17} stroke={1.6} />
      </button>
      <input ref={input} type="file" accept="image/*" hidden onChange={(event) => void choose(event.target.files?.[0])} />
    </>
  )
}

export function Toolbar(props: Props) {
  const { isPage, selection, act } = props
  return (
    <div className="toolbar" role="toolbar" aria-label="Editing">
      {groupsOf(props).map((group) => (
        <div className="group" key={group[0]?.label}>
          {group.map(({ icon: Shown, label, action, isOn, isOff }) => (
            <button key={label} className="icon" aria-label={label} title={label} aria-pressed={isOn} disabled={isOff} onMouseDown={keepFocus} onClick={() => act(action)}>
              <Shown size={17} stroke={1.6} />
            </button>
          ))}
        </div>
      ))}
      <div className="group">
        <LinkButton selection={selection} act={act} />
        {isPage && <PictureButton isOff={selection?.kind !== "page" || selection.block === null} act={act} />}
      </div>
    </div>
  )
}
