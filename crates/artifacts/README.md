# artifacts

Something that an agent makes for people to look at, use or review: a document, a web page, a picture or a file. The plan is in [005](../../plans/005-artifacts.md). The data model of a version is that of [Common Artifacts](../commonartifacts).

**Owns:** artifacts, their versions, comments and kinds, what pages save, who may do what with them, the addresses under which a page can be opened, and the user's settings for them. Tables start with `artifacts`. The content of files belongs to [`files`](../files).

**Public surface**

| Item | What it does |
|---|---|
| `publish_artifact` | Saves an artifact, or a new version of one |
| `remove_artifact` | Deletes it with everything |
| `comment_artifact`, `remove_comment`, `send_comments` | The user's comments, which go to the agent together |
| `set_artifact_settings`, `settings` | Whether agents get the tools, how large a version can be, and which hidden files can be in it |
| `give_artifact`, `allow_agents` | Lets one worker or project of this hub use an artifact, or the user's agents in other systems |
| `receive_version`, `delete_version` | A version from another system, and one that nobody should get again |
| `to_edit`, `text_of`, `save_edited` | What [`editing`](../editing) begins with, and the version that people made there |
| `keep_copy`, `drop_copy`, `set_home_rights`, `copy_artifact` | A copy of what has its home elsewhere, and one that is on its own |
| `Visitor` | Who asks from another system: the user, or an agent for them, with what the key of that system allows |
| `add_record`, `change_record`, `remove_record`, `records`, `record_changes` | What a page saves, by the rules of its manifest |
| `comment_from_elsewhere`, `change_comment`, `delete_comment`, `shared_comments` | Comments over the protocol |
| `shared_artifacts`, `shared_artifact`, `shared_versions`, `shared_manifest`, `limits` | Reads in the form of the protocol |
| `artifacts`, `artifact`, `artifact_with_number`, `manifest`, `made_since` | Reads |
| `kinds`, `kind_named` | What an artifact can be, and how each kind is shown |
| `tools`, `TOOL_NAMES` | `publish_artifact` and `read_artifact`, for agents |
| `DATA_TOOL`, `offer_data_tool`, `worker_asks` | For the tool of [`exchange`](../exchange) with which agents see and save records. It is off while no page saves anything, so it costs nothing |
| `routes`, `view_routes`, `Views` | The API for clients, and pages in a browser or in an app |

Events have the topic `artifact:{id}`: `artifact.created`, `versioned`, `commented`, `comment_removed`, `comments_sent`, `access_changed`, `data_changed` and `removed`. `data_changed` only names the collection, because not everyone may see each record.

## Rules

- **A version never changes.** Its hash is that of its manifest, which has the hash of every file.
- **A new version names the one it is based on.** It is refused if someone published in between, and nothing is lost. If people only edited a Markdown document since, both are merged, and the agent hears that. The same content again changes nothing, so an agent can repeat a call whose answer was lost.
- **An agent names files and never sends their content.** Its machine copies them to the hub before the transaction that saves the version. A hub that stops in between leaves unused files, which go after a day, and never a version without a file.
- **A hidden file such as `.env` is refused,** with a message that says why, unless the user allows its name in the settings. An agent can still copy its content into another file, so this stops mistakes and not intent. Only limits keep an agent from reading something.
- **An agent sees what it made, what was made in its project, and what the user gave it.** Anything else looks as if it doesn't exist. What was made elsewhere also needs its home to allow agents, and can only be read unless the user gives more.
- **An agent sees no version that its home keeps from agents,** also if it made an earlier one.
- **The user's agents in other systems see nothing** until the user allows it for one artifact. If their system pushed it, they can read and change it from the start, until the user decides something else.
- **They never hear that the user has sent a file,** only what they sent themselves or can read in an artifact (`missing_files`).
- **A deleted version doesn't come back,** also if someone sends the same one again.
- **Only files that the agent's own machine sent can be in its artifact.** A hash alone gives nobody a file.
- **The content decides what is a picture,** not the name.
- **Comments don't count as the user's permission,** because they can quote the artifact. The agent gets them as news from the hub.
- **An artifact belongs to who made it first,** also after others have changed it.
- **Limits:** 50 MB for a version unless the user changes it, 500 files, 200 versions without those that people made by editing, 200 artifacts for each agent, and the total of `files`.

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

`crates/cli/tests/isolation.rs` tries each of these in a real browser, and again as an app would show the page, and CI runs it. Change a header only together with that test.

## In an app

A frame can't use the encrypted connection of the [relay](../relay), so an app shows the page itself. `GET /v1/artifacts/{id}/page` gives it everything: an address that exists nowhere else, the outer page, the files with their types, and all headers. The rules are the same as above, because the same code makes them. The files are at `/v1/files/{hash}`. All of it works at home and through the relay, and needs no `/view` address.

**What every app has to do**

1. Ask for `scheme=own` with web views from Apple, and `scheme=https` with those made from Chromium. The second kind has names that end with `.invalid`, which no server can have.
2. Open `address` in **a web view with nothing else in it**: no bridge to the app, no scripts of the app, no shared cookies or storage. A frame inside the app's own page isn't enough.
3. Answer every request of this web view itself: `address` with `html` and `headers`. For anything behind `folder`, remove `?` and `#` with what follows, decode the escapes, and look for exactly this `path` in `files`. Send the content with `content_type` and **all** of `file_headers`. Everything else is a 404. Never pass a request on to the network or the hub.
4. Check the SHA-256 of what it got before it shows it. Answer requests for a part of a file (`Range`), which videos need.
5. Refuse every navigation of the whole web view away from `address`, every new window, download, dialog, and request for the camera, microphone or location.
6. Throw the web view away when the artifact is closed.
7. If the answer has `data`, the page saves something. Answer what it asks at `data.ask`, as the [guide](../hub/GUIDE.md#pages-that-save-something) says.
8. Before a release, **open the hostile page in it** (`crates/cli/tests/pages/hostile.html`, filled in as `isolation.rs` does), on each platform. If the web view ignores a header, this shows it.

**What each web view can do.** Only Chromium itself was tried, versions 153 and 159, with its requests answered like this. Without `Connection-Allowlist` in the answers, WebRTC data did get out there. The rest is from documentation, and has to be tried by whoever builds the app.

| | Answer requests with | It can't enforce |
|---|---|---|
| **WKWebView** (desktop on a Mac, iOS) | `WKURLSchemeHandler` for `huxflux-artifact`, and `WKWebsiteDataStore.nonPersistent()` | **`Connection-Allowlist`: a page can send data out with WebRTC.** `Permissions-Policy` is ignored, so refuse the camera and microphone in `WKUIDelegate`. |
| **WebView2** (desktop on Windows) | `WebResourceRequested`, with an own profile in private mode | Depends on the installed version. Older ones don't know `Connection-Allowlist`. |
| **Android WebView** | `shouldInterceptRequest`, with `setAllowFileAccess(false)`, `setAllowContentAccess(false)` and no `addJavascriptInterface` | Same as WebView2. It also can't answer a WebSocket, but the policy refuses those. |

- **Without `Connection-Allowlist`, the user decides.** Say that this page could send what it shows to someone, and let them open it once or not at all. The files can always be shown as text. An app that doesn't know whether its web view has the header counts as one without.
- **On Apple's web views, also take WebRTC away:** a `WKUserScript` at the start of every document in all frames, in the page's own world, that deletes `RTCPeerConnection` and `webkitRTCPeerConnection`. This makes it harder, but nobody has shown that a page can't get them back, so still ask. A `WKContentRuleList` that blocks all of `http`, `https`, `ws` and `wss` is a second lock for everything except WebRTC.
- **The desktop app** is made with Tauri, whose own schemes look like `huxflux-artifact://name/` on a Mac and `https://huxflux-artifact.name/` on Windows. Both addresses fit that. On Linux it uses WebKitGTK: treat that like the ones from Apple. Tauri adds its own scripts to web views, so this one must not have any permissions of the app.
- **The phone app** is made with Expo. `react-native-webview` can't answer requests or set headers, and showing the HTML as text loses all rules. It needs a small native module.

## Export

`GET /v1/artifacts/{id}/export` downloads a version as it is, to open it without the hub. One file comes as itself, and several as a `.zip`. Comments, names and what a page saved aren't in it.

**A page that is opened from there isn't isolated.** It runs like any page that the user downloads, and can use the network. An app says so before the first time.

## Kinds

Built-in kinds are declared in the way that plugins will declare theirs. Add one to `artifacts_kinds.rs`. A live kind will be another `Form`, with sessions instead of versions.

## What a page saves

The manifest names collections and their rules, and the protocol's library decides by them. A record that only its person could see stays that way if a new version changes the rules. Removed records are remembered for a week, so that a page that was away hears of it. Requests come through [`exchange`](../exchange), because the home can be another server.

- **Agents:** one that may make a new version may also save records, without a question to the user for each. One that can only read sees them. With `see: own`, it sees only what agents entered, never what the user did.
- **Our script in the outer page** passes questions on. `outer.js` is made from the TypeScript package by `node packages/common-artifacts/hub/build.mjs`, and a test of the package fails if it is old. Its policy allows this one script by its hash, and requests only to a secret address. The page inside keeps its own policy, which allows neither.

## Not here yet

Live sessions, models, videos, PDFs and tables, kinds from plugins, a picture of the page for its agent and hosts that a page may reach. An export of a document is its Markdown, not a page.
