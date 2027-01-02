/**
 * Only the editor, for the web view of an app. The app has all buttons and panels. It gets each `Report` of the editor
 * in its message handler `editor`, and calls `artifactEditor.do(…)` with a `Command`.
 */
import { ArtifactEditor, EditingConnection, type Command, type Report } from "@common-artifacts/editor"

import { connectionTo } from "./api.ts"

declare global {
  interface Window {
    artifactEditor: { do(command: Command): void; end(): void }
    webkit?: { messageHandlers: Record<string, { postMessage(message: unknown): void } | undefined> }
  }
}

/** These are between the editor and the server. */
const OWN = new Set<Report["type"]>(["connect", "send", "keep", "load"])

const given = new URLSearchParams(location.search)
const say = (report: Report) => window.webkit?.messageHandlers.editor?.postMessage(report)
const lost = (text: string) => say({ type: "kept", text })
const address = connectionTo(given.get("artifact") ?? "", given.get("as") ?? "", given.get("device") ?? "App", lost)
const connection = new EditingConnection(address, () => editor)
const editor = new ArtifactEditor(document.getElementById("editor")!, (report) => {
  connection.hear(report)
  if (!OWN.has(report.type)) say(report)
})
const dark = matchMedia("(prefers-color-scheme: dark)")
const look = () => editor.do({ type: "look", dark: dark.matches })
dark.addEventListener("change", look)
look()
window.artifactEditor = {
  do: (command) => editor.do(command),
  end: () => {
    connection.end()
    editor.end()
  },
}
editor.start()
