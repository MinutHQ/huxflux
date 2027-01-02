import { EditorNoticeBar, EditorPeople, EditorStatus, EditorStyles, EditorToolbar, useArtifactEditor } from "@common-artifacts/react"
import { IconAdjustmentsHorizontal, IconArrowLeft, IconHistory, IconSparkles, IconX } from "@tabler/icons-react"
import { useState } from "react"

import { askAgent, connectionTo, type Artifact } from "./api.ts"
import { History } from "./History.tsx"

interface Props {
  artifact: Artifact
  me: string
  isDark: boolean
  onBack: () => void
  onChanged: () => void
}

type Panel = "style" | "history" | null

export function ArtifactScreen({ artifact, me, isDark, onBack, onChanged }: Props) {
  const isPage = artifact.kind === "html"
  const editor = useArtifactEditor({ address: connectionTo(artifact.id, me, "Web"), isDark })
  const [panel, setPanel] = useState<Panel>(isPage && innerWidth > 1000 ? "style" : null)
  const [isWorking, setWorking] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const toggle = (wanted: Panel) => setPanel((now) => (now === wanted ? null : wanted))

  const letAgent = async () => {
    setWorking(true)
    setProblem(null)
    try {
      await askAgent(me, artifact.id)
      onChanged()
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error))
    }
    setWorking(false)
  }
  return (
    <main className="screen ca-editor" data-dark={isDark}>
      <header className="head">
        <button className="icon back" onClick={onBack} aria-label="Back to all artifacts">
          <IconArrowLeft size={18} stroke={1.6} />
        </button>
        <h2>{artifact.title}</h2>
        <EditorStatus editor={editor} />
        <EditorPeople editor={editor} />
        <button className="agent" onMouseDown={(event) => event.preventDefault()} onClick={() => void letAgent()} disabled={isWorking} title="A pretend agent changes one thing after the other, while you go on writing">
          <IconSparkles size={16} stroke={1.6} className={isWorking ? "busy" : ""} />
          <span>{isWorking ? "Agent works. Keep writing." : "Let the agent edit"}</span>
        </button>
        {isPage && (
          <button className="icon" aria-pressed={panel === "style"} onClick={() => toggle("style")} aria-label="Style" title="Style">
            <IconAdjustmentsHorizontal size={18} stroke={1.6} />
          </button>
        )}
        <button className="icon" aria-pressed={panel === "history"} onClick={() => toggle("history")} aria-label="Versions" title="Versions">
          <IconHistory size={18} stroke={1.6} />
        </button>
      </header>
      <EditorToolbar editor={editor} kind={artifact.kind} />
      <EditorNoticeBar editor={editor} />
      {problem && (
        <div className="notice" role="alert">
          <p>{problem}</p>
          <button className="icon" onClick={() => setProblem(null)} aria-label="Close">
            <IconX size={16} stroke={1.6} />
          </button>
        </div>
      )}
      <div className="desk">
        <div className="canvas" ref={editor.place} />
        {panel === "style" && <EditorStyles editor={editor} />}
        {panel === "history" && <History artifact={artifact} me={me} version={editor.state.version} onChanged={onChanged} />}
      </div>
    </main>
  )
}
