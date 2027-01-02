# @common-artifacts/react

The editor for [Common Artifacts](../common-artifacts/README.md) in React 19: everything in one component, single parts, or only a hook. The server needs [@common-artifacts/editing](../common-artifacts-editing/README.md), or anything else with the same API.

```tsx
import { EditorWithTools } from "@common-artifacts/react"
import "@common-artifacts/react/styles.css"

const address = { url: `/api/artifacts/${id}/editing`, headers: { authorization: `Bearer ${token}` } }

<div style={{ height: "100dvh" }}>
  <EditorWithTools key={`${id} ${me}`} address={address} kind="markdown" isDark={isDark} />
</div>
```

It works with Vite and others without any setup. **Load it only where somebody edits,** such as with `lazy`, because the editor is about 1.6 MB compressed.

| Level | |
|---|---|
| `EditorWithTools` | Status, people, toolbar, document and the panel for styles |
| `EditorToolbar`, `EditorStyles`, `EditorStatus`, `EditorPeople`, `EditorNoticeBar` | The same one by one. Each gets `editor`, which comes from the hook. Put them in an element with the class `ca-editor` |
| `toolsFor` | The buttons as data: name, label, action, on or off. For your own buttons and icons |
| `useArtifactEditor` | Only the state and the actions |

```tsx
const editor = useArtifactEditor({ address, isDark })
const [history, headings, marks] = toolsFor({ kind: "markdown", ...editor })

<MyButton pressed={marks[0].isOn} onMouseDown={(event) => event.preventDefault()} onClick={() => editor.act(marks[0].action)} />
<div ref={editor.place} style={{ height: "100%" }} />
```

- **Colours and sizes** are CSS variables such as `--ca-paper`, `--ca-text` and `--ca-accent`. Set them on `.ca-editor`. [styles.css](./styles.css) has all of them.
- **Another `url` opens another document.** Everything else in `address` can change at any time, such as a token. Use a `key` with the person, if somebody else can sign in on the same page.
- **Prevent the default of `mousedown`** in your own buttons. Otherwise the editor loses its selection.
- **`notice` is for the user.** With the type `lost`, it has words that didn't fit in any more, so let them be copied.
- **With `storage: localStorage` in `address`,** words that couldn't be sent are kept until the next visit. They aren't encrypted there.
