# artifacts

Something that an agent makes for people to look at, use or review: a document, a web page, a picture or a file. The plan is in [005](../../plans/005-artifacts.md). The data model of a version is that of [Open Artifacts](../openartifacts).

**Owns:** artifacts, their versions, comments and kinds, the addresses under which a page can be opened, and the user's settings for them. Tables start with `artifacts`. The content of files belongs to [`files`](../files).

**Public surface**

| Item | What it does |
|---|---|
| `publish_artifact` | Saves an artifact, or a new version of one |
| `remove_artifact` | Deletes it with everything |
| `comment_artifact`, `remove_comment`, `send_comments` | The user's comments, which go to the agent together |
| `set_artifact_settings`, `settings` | Whether agents get the tools, how large a version can be, and which hidden files can be in it |
| `artifacts`, `artifact`, `artifact_with_number`, `manifest`, `made_since` | Reads |
| `kinds`, `kind_named` | What an artifact can be, and how each kind is shown |
| `tools`, `TOOL_NAMES` | `publish_artifact` and `read_artifact`, for agents |
| `routes`, `view_routes`, `Views` | The API for clients, and pages in a browser |

Events have the topic `artifact:{id}`: `artifact.created`, `versioned`, `commented`, `comment_removed`, `comments_sent` and `removed`.

## Rules

- **A version never changes.** Its hash is that of its manifest, which has the hash of every file.
- **A new version names the one it is based on.** It is refused if someone published in between, and nothing is lost. The same content again changes nothing, so an agent can repeat a call whose answer was lost.
- **An agent names files and never sends their content.** Its machine copies them to the hub before the transaction that saves the version. A hub that stops in between leaves unused files, which go after a day, and never a version without a file.
- **A hidden file such as `.env` is refused,** with a message that says why, unless the user allows its name in the settings. An agent can still copy its content into another file, so this stops mistakes and not intent. Only limits keep an agent from reading something.
- **An agent sees what it made and what was made in its project.** Anything else looks as if it doesn't exist.
- **Only files that the agent's own machine sent can be in its artifact.** A hash alone gives nobody a file.
- **The content decides what is a picture,** not the name.
- **Comments don't count as the user's permission,** because they can quote the artifact. The agent gets them as news from the hub.
- **An artifact belongs to who made it first,** also after others have changed it.
- **Limits:** 50 MB for a version unless the user changes it, 500 files, 200 versions, 200 artifacts for each agent, and the total of `files`.

## How a page is shown

**A page is a stranger's page.** An agent can have copied anything into it. `POST /v1/artifacts/{id}/view` gives a secret address for one version. It works for an hour, and ends with the client, the artifact or the hub.

```
app ─▶ frame: our outer page ─▶ frame: the agent's page
        decides where the          can use scripts and its own files,
        inner frame may go         and nothing else
```

| It can't | Because of |
|---|---|
| Read the app, its storage or its token | `sandbox` without `allow-same-origin`: an origin that nobody else has |
| Use the hub's API or another artifact | The policy names the folder of this version only. Never use `'self'` there: it means the whole hub. |
| Send anything out by moving to another address | `frame-src` of the outer page |
| Send anything out with WebRTC | `Connection-Allowlist`. **Only new Chromium browsers know it.** Clients have to ask the user in others. |
| Open windows, forms or dialogs, or use the camera | `sandbox` and `Permissions-Policy` |

`crates/cli/tests/isolation.rs` tries each of these in a real browser, and CI runs it. Change a header only together with that test.

A page isn't shown through the [relay](../relay), because a frame can't use the encrypted connection. The files are still available there.

## Kinds

Built-in kinds are declared in the way that plugins will declare theirs. Add one to `artifacts_kinds.rs`. A live kind will be another `Form`, with sessions instead of versions.

## Not here yet

Live sessions, models, videos, PDFs and tables, kinds from plugins, a picture of the page for its agent, hosts that a page may reach, export, and other servers.
