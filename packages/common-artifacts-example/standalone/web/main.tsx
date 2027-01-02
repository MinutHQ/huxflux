import { EditorWithTools, toolsFor, useArtifactEditor } from "@common-artifacts/react"
import "@common-artifacts/react/styles.css"
import { StrictMode } from "react"
import { createRoot } from "react-dom/client"

const given = new URLSearchParams(location.search)
const kind = given.get("kind") ?? "markdown"
const address = { url: `/artifacts/${kind}/editing`, headers: { "x-person": given.get("as") ?? "ada" } }

/** An app with buttons of its own. */
function OwnLook() {
  const editor = useArtifactEditor({ address })
  return (
    <div style={{ height: "100%" }}>
      {toolsFor({ kind, ...editor }).flat().map(({ name, label, action, isOn }) => (
        <button key={name} aria-pressed={isOn} onMouseDown={(event) => event.preventDefault()} onClick={() => editor.act(action)}>{label}</button>
      ))}
      <div ref={editor.place} style={{ height: "90%" }} />
    </div>
  )
}

const shown = given.has("own") ? <OwnLook /> : <EditorWithTools address={address} kind={kind} isDark={given.has("dark")}><strong>Trip</strong></EditorWithTools>
createRoot(document.getElementById("root")!).render(<StrictMode>{shown}</StrictMode>)
