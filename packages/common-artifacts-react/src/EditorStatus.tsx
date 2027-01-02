import type { EditorHandle } from "./useArtifactEditor.ts"

function statusOf({ connected, unsent, version }: EditorHandle["state"]): string {
  if (connected) return unsent ? "Sending" : "All changes are in"
  if (version === "") return "Opening"
  return unsent ? "Offline. Your changes wait here." : "Offline"
}

/** Whether everything that the user wrote has arrived. */
export function EditorStatus({ editor: { state } }: { editor: EditorHandle }) {
  return <span className="ca-status" data-warn={!state.connected && state.version !== ""} role="status">{statusOf(state)}</span>
}

/** Everybody else who has it open. */
export function EditorPeople({ editor: { state } }: { editor: EditorHandle }) {
  return (
    <ul className="ca-people" aria-label="Also here">
      {state.people.map((one) => (
        <li key={one.editor} style={{ background: one.color }} title={`${one.name}, ${one.device}`}>
          {one.name.slice(0, 1)}
          <span className="ca-hidden">{one.name}, {one.device}</span>
        </li>
      ))}
    </ul>
  )
}
