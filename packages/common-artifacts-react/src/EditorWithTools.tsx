import { IconX } from "@tabler/icons-react"
import type { ReactNode } from "react"

import { EditorPeople, EditorStatus } from "./EditorStatus.tsx"
import { EditorStyles } from "./EditorStyles.tsx"
import { EditorToolbar } from "./EditorToolbar.tsx"
import { useArtifactEditor, type EditorHandle, type EditorNotice, type UseArtifactEditor } from "./useArtifactEditor.ts"

export interface EditorWithToolsProps extends UseArtifactEditor {
  /** Of the artifact, `markdown` or `html`. */
  kind: string
  /** Before the status, such as a title. */
  children?: ReactNode
}

export function EditorNoticeBar({ editor: { notice, dismiss } }: { editor: EditorHandle }) {
  if (!notice) return null
  const textOf = (one: EditorNotice) => (one.type === "lost" ? `${one.message}\n${one.words}` : one.message)
  return (
    <div className="ca-notice" role="alert">
      <p>{textOf(notice)}</p>
      <button type="button" className="ca-icon" onClick={dismiss} aria-label="Close">
        <IconX size={16} stroke={1.6} />
      </button>
    </div>
  )
}

/** Everything in one piece. It fills its parent, which needs a height. Load `styles.css` once. */
export function EditorWithTools({ kind, children, ...options }: EditorWithToolsProps) {
  const editor = useArtifactEditor(options)
  return (
    <div className="ca-editor" data-dark={options.isDark ?? false}>
      <header className="ca-head">
        {children}
        <EditorStatus editor={editor} />
        <EditorPeople editor={editor} />
      </header>
      {!options.isReadOnly && <EditorToolbar editor={editor} kind={kind} />}
      <EditorNoticeBar editor={editor} />
      <div className="ca-desk">
        <div className="ca-canvas" ref={editor.place} />
        {kind === "html" && !options.isReadOnly && <EditorStyles editor={editor} />}
      </div>
    </div>
  )
}
