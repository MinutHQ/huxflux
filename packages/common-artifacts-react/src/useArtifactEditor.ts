import {
  ArtifactEditor, EditingConnection, type Action, type EditingAddress, type PageSelection, type Report, type TextSelection,
} from "@common-artifacts/editor"
import { useCallback, useEffect, useRef, useState, type RefObject } from "react"

export type EditorState = Omit<Extract<Report, { type: "state" }>, "type">

/** Something to tell the user. `message` is in English, so use `type` and `code` for your own words. */
export type EditorNotice =
  /** Editing is over, such as after the user lost access. */
  | { type: "closed"; code: string; message: string }
  /** What the user wrote and the document couldn't take in any more. Offer these words to copy. */
  | { type: "lost"; words: string; message: string }
  /** Scripts make this page, so nothing in it can be edited by hand. */
  | { type: "only_scripts"; message: string }

export interface UseArtifactEditor {
  /**
   * Where the server answers. Only another `url` opens another document. Everything else can change at any time, such
   * as a token in `headers`, and counts from the next request.
   */
  address: EditingAddress
  isDark?: boolean
  isReadOnly?: boolean
  /** In pixels. */
  textSize?: number
  /** The user opens a link. Without this, it opens in a new window. */
  onFollow?: (url: string) => void
}

export interface EditorHandle {
  /** Give this to the element that the document goes into. It needs a height. */
  place: RefObject<HTMLDivElement | null>
  state: EditorState
  selection: TextSelection | PageSelection | null
  notice: EditorNotice | null
  dismiss: () => void
  act: (action: Action) => void
}

const AT_FIRST: EditorState = { connected: false, unsent: false, canUndo: false, canRedo: false, version: "", people: [] }
const lostWords = (words: string): EditorNotice => ({ type: "lost", words, message: "The document began again, and these words of yours didn't fit in." })
const openWindow = (url: string) => void window.open(url, "_blank", "noopener,noreferrer")

/** The same address for as long as the editor lives, with the newest of everything else. */
function following(latest: { current: UseArtifactEditor }, lost: (words: string) => void): EditingAddress {
  const { url, files, storage } = latest.current.address
  return {
    url,
    get headers() {
      return latest.current.address.headers ?? {}
    },
    fetch: (input, init) => (latest.current.address.fetch ?? globalThis.fetch)(input, init),
    lost: (words) => {
      lost(words)
      latest.current.address.lost?.(words)
    },
    ...(files !== undefined && { files }),
    ...(storage && { storage }),
  }
}

/** The editor without any look of its own. Draw the buttons and panels yourself, or take those of this package. */
export function useArtifactEditor(options: UseArtifactEditor): EditorHandle {
  const { address, isDark = false, isReadOnly = false, textSize } = options
  const place = useRef<HTMLDivElement>(null)
  const editor = useRef<ArtifactEditor>(null)
  const latest = useRef(options)
  const [state, setState] = useState(AT_FIRST)
  const [selection, setSelection] = useState<TextSelection | PageSelection | null>(null)
  const [notice, setNotice] = useState<EditorNotice | null>(null)

  useEffect(() => {
    latest.current = options
  })

  useEffect(() => {
    if (!place.current) return
    let isOver = false
    const hear = (report: Report) => {
      connection.hear(report)
      if (isOver) return
      if (report.type === "state") setState(report)
      else if (report.type === "selection") setSelection(report.selection)
      else if (report.type === "follow") (latest.current.onFollow ?? openWindow)(report.url)
      else if (report.type === "closed") setNotice(report)
      else if (report.type === "kept") setNotice(lostWords(report.text))
      else if (report.type === "page" && report.isEmpty) setNotice({ type: "only_scripts", message: "Scripts make this page, so an agent has to change it." })
    }
    const connection = new EditingConnection(following(latest, (words) => setNotice(lostWords(words))), () => current)
    const current = new ArtifactEditor(place.current, hear)
    editor.current = current
    current.start()
    return () => {
      isOver = true
      // First the editor, because it gives the connection what has to be kept.
      current.end()
      connection.end()
      editor.current = null
      setState(AT_FIRST)
      setSelection(null)
      setNotice(null)
    }
  }, [address.url])

  useEffect(() => {
    editor.current?.do({ type: "look", dark: isDark, readOnly: isReadOnly, ...(textSize !== undefined && { textSize }) })
  }, [address.url, isDark, isReadOnly, textSize])

  const act = useCallback((action: Action) => editor.current?.do({ type: "do", action }), [])
  const dismiss = useCallback(() => setNotice(null), [])
  return { place, state, selection, notice, dismiss, act }
}
