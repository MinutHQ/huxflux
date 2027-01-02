import {
  ArtifactEditor, EditingConnection, type Action, type PageSelection, type Report, type TextSelection,
} from "@common-artifacts/editor"
import { useCallback, useEffect, useRef, useState } from "react"

import { connectionTo } from "./api.ts"

export type EditorState = Omit<Extract<Report, { type: "state" }>, "type">
const AT_FIRST: EditorState = { connected: false, unsent: false, canUndo: false, canRedo: false, version: "", people: [] }

interface Options {
  artifact: string
  me: string
  isDark: boolean
}

/** An editor in the element that gets `place`. Everything around it is up to you. */
export function useArtifactEditor({ artifact, me, isDark }: Options) {
  const place = useRef<HTMLDivElement>(null)
  const editor = useRef<ArtifactEditor>(null)
  const [state, setState] = useState(AT_FIRST)
  const [selection, setSelection] = useState<TextSelection | PageSelection | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  useEffect(() => {
    if (!place.current) return
    const lose = (words: string) => setNotice(`The document began again. These words of yours didn't fit in:\n${words}`)
    const hear = (report: Report) => {
      connection.hear(report)
      if (report.type === "state") setState(report)
      else if (report.type === "selection") setSelection(report.selection)
      else if (report.type === "follow") window.open(report.url, "_blank", "noopener,noreferrer")
      else if (report.type === "closed") setNotice(report.message)
      else if (report.type === "kept") lose(report.text)
      else if (report.type === "page" && report.isEmpty) setNotice("Scripts make this page, so an agent has to change it.")
    }
    const connection = new EditingConnection(connectionTo(artifact, me, "Web", lose), () => current)
    const current = new ArtifactEditor(place.current, hear)
    editor.current = current
    current.start()
    return () => {
      connection.end()
      current.end()
      editor.current = null
    }
  }, [artifact, me])

  useEffect(() => editor.current?.do({ type: "look", dark: isDark }), [artifact, me, isDark])

  const act = useCallback((action: Action) => editor.current?.do({ type: "do", action }), [])
  const dismiss = useCallback(() => setNotice(null), [])
  return { place, state, selection, notice, dismiss, act }
}
