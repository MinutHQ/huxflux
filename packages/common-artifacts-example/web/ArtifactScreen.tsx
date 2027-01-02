import { IconAdjustmentsHorizontal, IconArrowLeft, IconHistory, IconSparkles, IconX } from "@tabler/icons-react"
import { useState } from "react"

import { askAgent, type Artifact } from "./api.ts"
import { History } from "./History.tsx"
import { StylePanel } from "./StylePanel.tsx"
import { Toolbar } from "./Toolbar.tsx"
import { useArtifactEditor, type EditorState } from "./useArtifactEditor.ts"

interface Props {
  artifact: Artifact
  me: string
  isDark: boolean
  onBack: () => void
  onChanged: () => void
}

type Panel = "style" | "history" | null

function Status({ connected, unsent, version }: EditorState) {
  if (!connected) return <span className="status warn" role="status">{version === "" ? "Opening" : unsent ? "Offline. Your changes wait here." : "Offline"}</span>
  return <span className="status" role="status">{unsent ? "Sending" : "All changes are in"}</span>
}

function People({ people }: { people: EditorState["people"] }) {
  return (
    <ul className="people" aria-label="Also here">
      {people.map((one) => (
        <li key={one.editor} style={{ background: one.color }} title={`${one.name}, ${one.device}`}>
          {one.name.slice(0, 1)}
          <span className="hidden">{one.name}, {one.device}</span>
        </li>
      ))}
    </ul>
  )
}

export function ArtifactScreen({ artifact, me, isDark, onBack, onChanged }: Props) {
  const isPage = artifact.kind === "html"
  const { place, state, selection, notice, dismiss, act } = useArtifactEditor({ artifact: artifact.id, me, isDark })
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
  const message = problem ?? notice
  return (
    <main className="screen">
      <header className="head">
        <button className="icon back" onClick={onBack} aria-label="Back to all artifacts">
          <IconArrowLeft size={18} stroke={1.6} />
        </button>
        <h2>{artifact.title}</h2>
        <Status {...state} />
        <People people={state.people} />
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
      <Toolbar {...{ isPage, selection, act }} canUndo={state.canUndo} canRedo={state.canRedo} />
      {message && (
        <div className="notice" role="alert">
          <p>{message}</p>
          <button className="icon" onClick={() => (problem ? setProblem(null) : dismiss())} aria-label="Close">
            <IconX size={16} stroke={1.6} />
          </button>
        </div>
      )}
      <div className="desk">
        <div className="canvas" ref={place} />
        {panel === "style" && <StylePanel selection={selection?.kind === "page" ? selection : null} act={act} />}
        {panel === "history" && <History artifact={artifact} me={me} version={state.version} onChanged={onChanged} />}
      </div>
    </main>
  )
}
