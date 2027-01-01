# editing

People and agents edit an artifact at the same time, and everybody sees it as it happens. Markdown today, pages next. See [plan 012](../../plans/012-editing-artifacts.md), and for the editor itself [artifact-editor](../../packages/artifact-editor/README.md).

**Owns:** what is being edited, its steps, and who took part. Tables start with `editing`. Versions belong to [`artifacts`](../artifacts), and merging to [`documents`](../documents).

**Public surface**

| Item | What it does |
|---|---|
| `routes` | `/v1/artifacts/{id}/editing`: a stream of what others do, and two requests to send changes and the cursor |
| `Editing` | The same for other parts of the hub: `open`, `change`, `point` |
| `EditingService` | Saves versions, takes in those of agents, and ends what may not go on |

## How it goes

1. An app opens the stream and gets everything so far, and a number for its editor.
2. It sends what the user does as Loro's JSON updates. The hub checks it, saves it, and passes it on.
3. After a pause, the result becomes a version of the artifact, like any other.
4. An agent publishes a version as always. What is different from the version that it read comes into the document.

After a lost connection, the app says what it has and gets the rest. Then it sends everything of its own that the hub doesn't have. Sending the same twice does nothing.

## Rules

- **Each change needs `write`,** checked in the same transaction that saves it. Whoever loses access is out at once.
- **The hub says who somebody is.** An editor can only continue as the editor that the same app was before, and only change in its own name.
- **Cursors and names are only passed on.** The hub doesn't read a cursor and never saves it.
- **The open document is never ahead of the database.** After a failure, it is thrown away and read again.
- **A version that can't be saved loses nothing.** The document stays, and the hub tries again after a minute.
- **If the user deletes a version, editing begins again** with the newest. Otherwise, what they deleted would still be in the steps. Editors with unsent words give them back to the user.

| Limit | |
|---|---|
| A version is saved | One minute after the last change, or ten minutes after the first. When the last person leaves, five seconds later |
| Steps are kept | Seven days after the last use, if everything is in a version |
| People in a document | 50 |
| Open documents | 200 |
| Requests of one editor | 60 in a second, and 120 at once. 16 KB count as one |
| Versions from editing | 5,000 for an artifact. They don't count for the 200 that agents can publish |

## Not yet

- **Artifacts whose home is another system** can't be edited here.
- **Other systems can't edit artifacts of this hub.** The crate can do it, but there is no address for them.
