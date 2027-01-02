import { HighlightStyle, syntaxHighlighting } from "@codemirror/language"
import type { Extension } from "@codemirror/state"
import { EditorView } from "@codemirror/view"
import { tags } from "@lezer/highlight"

/** Apps change these to their own, on the element around the editor or any above it. */
const looks = EditorView.theme({
  "&": { color: "var(--editor-text)", backgroundColor: "var(--editor-background)", fontSize: "var(--editor-size, 16px)", height: "100%" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--editor-font, system-ui, sans-serif)", lineHeight: "1.65", overflow: "auto" },
  ".cm-content": {
    boxSizing: "border-box",
    caretColor: "var(--editor-text)",
    margin: "0 auto",
    maxWidth: "46rem",
    minHeight: "100%",
    padding: "1.5rem clamp(1rem, 4vw, 2.5rem) 40vh",
  },
  ".cm-line": { padding: "0" },
  ".cm-cursor": { borderLeftColor: "var(--editor-text)", borderLeftWidth: "2px" },
  ".cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": {
    backgroundColor: "var(--editor-selection)",
  },
  ".editor-code": { backgroundColor: "var(--editor-surface)", fontFamily: "var(--editor-code-font)", fontSize: "0.88em", padding: "0 0.8em" },
  ".editor-table, .editor-html": { fontFamily: "var(--editor-code-font)", fontSize: "0.88em" },
  ".editor-html": { color: "var(--editor-quiet)" },
  ".editor-quote": { borderLeft: "3px solid var(--editor-line)", color: "var(--editor-quiet)", paddingLeft: "0.9em" },
  ".editor-rule": { borderBottom: "1px solid var(--editor-line)", color: "var(--editor-quiet)", lineHeight: "1" },
  ".editor-bullet": { color: "var(--editor-quiet)" },
  ".editor-box": { accentColor: "var(--editor-accent)", height: "1.05em", margin: "0 0.35em 0 0", verticalAlign: "-0.15em", width: "1.05em" },
  ".editor-picture": { backgroundColor: "var(--editor-surface)", borderRadius: "4px", color: "var(--editor-quiet)", padding: "0.1em 0.4em" },
  ".editor-caret": { borderLeft: "2px solid var(--person)", marginLeft: "-1px", marginRight: "-1px", position: "relative" },
  ".editor-caret-name": {
    backgroundColor: "var(--person)",
    borderRadius: "3px 3px 3px 0",
    bottom: "100%",
    color: "#fff",
    font: "600 11px/1.5 system-ui, sans-serif",
    left: "-2px",
    padding: "0 5px",
    pointerEvents: "none",
    position: "absolute",
    userSelect: "none",
    whiteSpace: "nowrap",
    zIndex: "1",
  },
  // The name would be cut off above the first line.
  ".cm-line:first-child .editor-caret-name, .editor-caret-name.is-below": { bottom: "auto", top: "100%", borderRadius: "0 3px 3px 3px" },
})

const words = HighlightStyle.define([
  { tag: tags.heading1, fontSize: "1.8em", fontWeight: "700", lineHeight: "1.3" },
  { tag: tags.heading2, fontSize: "1.4em", fontWeight: "700", lineHeight: "1.4" },
  { tag: tags.heading3, fontSize: "1.2em", fontWeight: "650" },
  { tag: [tags.heading4, tags.heading5, tags.heading6], fontWeight: "650" },
  { tag: tags.strong, fontWeight: "700" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: tags.link, color: "var(--editor-accent)", textDecoration: "underline", textUnderlineOffset: "0.15em" },
  { tag: tags.url, color: "var(--editor-accent)" },
  { tag: tags.monospace, fontFamily: "var(--editor-code-font)", fontSize: "0.94em" },
  { tag: [tags.processingInstruction, tags.contentSeparator, tags.labelName], color: "var(--editor-quiet)" },
])

export const theme: Extension = [looks, syntaxHighlighting(words)]

/** The colours if the app says nothing else. */
export const colors = `
.artifact-editor {
  --editor-background: #ffffff;
  --editor-text: #1f1d1a;
  --editor-quiet: #6b665e;
  --editor-line: #d8d3ca;
  --editor-surface: #f4f1ec;
  --editor-accent: #1a5fb4;
  --editor-selection: #cfe0f7;
  --editor-code-font: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
  height: 100%;
}
.artifact-editor.dark {
  --editor-background: #1c1a18;
  --editor-text: #ece8e1;
  --editor-quiet: #a39c91;
  --editor-line: #47423b;
  --editor-surface: #292622;
  --editor-accent: #8ab8f5;
  --editor-selection: #2f4566;
}
`
