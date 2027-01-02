# Build a client

From nothing to an app that works with a hub. You need Rust, `curl` and `jq`. CI runs every command on this page.

## Start a hub to try things with

```sh
cargo run -p huxflux-example -- --away
```

This is the real hub with made-up work. Its [agents are scripted](../example/README.md), so it needs no account and no internet, and it never touches your own Huxflux. When it is ready, it prints a few lines that begin with `export`. Copy them into a second terminal, and go on there.

To design screens without a hub, use the [example data](../example/README.md#example-data): real answers of the API, and a recorded day of events.

## Pair

The user makes a code on a device that is connected already. It works once, for ten minutes. Your app changes it for a token of its own, which never ends unless the user removes the app. Keep it in the system's keychain.

```sh
CODE=$(curl -sS --fail-with-body "$HUB/v1/pairing-codes" -H "Authorization: Bearer $LOCAL_TOKEN" \
  --json '{"device": "client"}' | jq -r .code)
TOKEN=$(curl -sS --fail-with-body "$HUB/v1/clients/pair" \
  --json "{\"code\": \"$CODE\", \"name\": \"My app\"}" | jq -r .token)

ask() { curl -sS --fail-with-body -H "Authorization: Bearer $TOKEN" "$@"; }
```

An app on the same computer as the hub needs no code: the token is in the file `local-token` in the hub's folder, usually `~/.huxflux/hub`. The file `address` next to it says where the hub listens. It is there only while the hub runs. If nothing answers there, the hub was killed.

## Load a list

```sh
ask "$HUB/v1/agents" > agents.json
jq -r '.data | sort_by(-.active_at_ms) | .[:5][] | "\(.activity)  \(.name)"' agents.json
SEQ=$(jq .seq agents.json)
```

Most answers are `{"seq": …, "data": …}`. `seq` says up to which event the data is complete. An `agent` in the API is what the user sees as a chat.

| Screen | Requests |
|---|---|
| List of chats | `/v1/agents`. Sort by `active_at_ms`, and show `activity` and `reading.unread` as they are. While `activity` is `working`, `doing.text` says what it does, such as "Editing tour.ts". `repository` and `line` say where it works. They change with `repository.changed` and `workspace.line_changed`, so follow these too. Those with `pinned_at_ms` come first. Projects can have it too |
| The archive | `/v1/agents?archived=true`. Restore with `…/restore`. A message of the user restores a chat too |
| A chat | `/v1/agents/{id}`, `…/transcript`, `…/questions`, `…/queue`, and `/v1/workspaces/{id}/changes` for the changed files |
| Needs you | `/v1/needs-you` |
| A project's board | `/v1/projects/{id}`, `/v1/tasks?project={id}`, `/v1/pulls?project={id}` |

The transcript comes **newest first**. Load older entries with `?before=` and the smallest `position` that you have.

**When something began and ended:** `…/turns` has each turn with `started_at_ms`, `ended_at_ms`, and the `failure` if it failed. That isn't in the transcript, so show it after the last entry of that turn. Each entry names its `turn`. A `tool_call` has `at_ms` and `ended_at_ms`, and a command the `exitCode` if the coding agent says it.

**When the conversation got shorter,** it has an entry of kind `compaction`. The coding agent sums up what was said, so that its model has room again. The chat keeps everything.

- **The entry changes until it is done,** like a `tool_call`. Its `content.status` is `in_progress` and then `completed`, `failed` or `cancelled`. `started_by` says if the user wanted it or the `harness` did it by itself. `tokens_before`, `tokens_after` and `error` are there only if they are known.
- **For a "Compact now" button,** send the message `/compact` with `"command": "always"`. Show the button only if `…/commands` lists `compact`, and while no turn is running. It is a turn like any other. With Claude and Codex, the entry says how it went. Pi has no such entry, and writes it as text. So show that it goes on as long as the turn does, and take the numbers from `context` in `…/usage`, which is missing if nobody knows it.
- **How long the prompt cache lasts** isn't known. No coding agent reports it.

**A form** has a JSON Schema for its answer, and `fields` with the names in the order to show them in. Most languages forget the order of a JSON object.

**Before you delete a chat,** get `/v1/workspaces/{id}/unsaved` and warn the user if there is work, or if nobody can look now. Then `DELETE /v1/agents/{id}`, with `?discard_changes=true` only if the user gave that work up. It stays in the archive with `is_deleting` until `agent.deleted` comes. After `agent.deleting_failed`, show the reason.

## Follow what happens

Load first, then follow from the `seq` of what you loaded. So nothing is missing in between, and nothing comes twice. This starts a chat and waits until it asks something:

```sh
MACHINE=$(ask "$HUB/v1/machines" | jq -r '.data[0].id')
AGENT=$(ask "$HUB/v1/agents" --json "{\"harness\": \"scripted\", \"machine\": \"$MACHINE\",
  \"message\": {\"text\": \"permission\"}}" | jq -r .id)
grep -m1 '"question.asked"' < <(ask -N "$HUB/v1/events?after=$SEQ&topics=agent:$AGENT")
```

- **One stream is enough** for the whole app. Without `topics`, it has everything. With `chats`, only these agents come word by word, which saves a phone most of the traffic.
- **Remember the last `id`.** After a lost connection, ask again with it as `after`. The hub sends what you missed. An empty comment says that you have everything so far. If nothing comes for 30 seconds, not even that, the connection is dead.
- **If you loaded several things,** follow from the smallest `seq`, and skip events for data that has a larger one.
- **After `reset`** the hub can't say what you missed, such as after a week. Load everything again. This event has no `id`.
- **Say what the user is looking at** with `looking_at=` and the IDs of those agents. No device is notified about them as long as you follow. Leave it out while your window is in the background, and after some minutes without input. Otherwise a chat left open on a computer would be silent on the phone.
- **For changed files,** name the workspaces in `show=`. The hub keeps them up to date as long as you follow. It says nothing about the user.
- **Ignore events that you don't know.** New ones come with each version. `KnownEvent` in openapi.json lists those of today, and what each has as `data`.
- **Wait a little longer after each failed try,** up to 30 seconds, and try at once when the network is back.

An event tells what changed. What changes often can be kept up to date from events alone:

| Event about `agent:…` | What to do |
|---|---|
| `entry.added` | Add `data`, which is a whole entry |
| `entry.changed` | Replace the `content` and `ended_at_ms` of the entry with this `id` |
| `turn.changed` | Replace the turn with this `id`, if you show turns |
| `entry.text` | Put `text` at the end of `content.text` |
| `entry.reactions` | Replace the `reactions` of the entry with this `id` |
| `entry.pinned` | Set the `pinned_at_ms` of the entry with this `id` |
| `agent.moved`, `agent.version_changed` | Load the transcript again |
| `agent.doing_changed` | Replace `doing` of this agent in your lists. It comes at most every few seconds for each agent |

For everything else, load again what the `topic` names: after `agent:…` that chat, after `task:…` that task, and so on. Wait 100 ms first, so that ten events cause one request. `needs_you.changed` says when to load `/v1/needs-you` again, so don't work out the list yourself.

## Start a chat with what the user chose

`PUT /v1/new-chats` saves the coding agent and settings that new chats start with, the same on every device:

```sh
ask -X PUT "$HUB/v1/new-chats" --json '{"harness": "scripted", "settings": {"model": "small"}}'
```

`POST /v1/agents` without a `harness` uses them. Settings that it names win, and the others come from the defaults. Without a default, the answer is `no_harness`. Accounts have defaults of their own, per machine, repository and project, in `/v1/default-accounts`.

For what there is to choose, ask `GET /v1/harness-settings?harness=&machine=`. It has the models, effort, modes and switches as the last agent with this harness listed them, so nothing has to run.

- **Load it again after `harness_settings.changed`,** which names the `harness` and the `machine`. It comes when there is something else to choose, such as a new model.
- **`known`** says which setting means the plan mode and which the fast mode, with the values for on and off. Each harness has its own names for them.
- **`from` is `another_machine`** if nobody has used the harness on this one yet. The models can differ there.
- **`offered` is `null`** if nobody has used it anywhere. Start the chat with the harness's own default, or with what the user types: `settings` also takes `model`, `thought_level` and `mode`, and the machine checks them.

`GET` and `PUT /v1/favourite-models` keep the models that the user wants to find first, in their order and on every device.

To let the user choose where the work starts, list the branches with `GET /v1/repositories/{id}/lines`, and send the chosen one as `base`. For a repository that isn't added yet, `GET /v1/lines?machine=&folder=` or `?url=` lists them, and `POST /v1/repositories` takes the `base` too.

## Know the computer that your app runs on

The hub can be on another computer than your app. So to say "This Mac", or to open a folder in an editor, look for the machine that is the same computer. Each one in `/v1/machines` has a `computer`, such as `spl_…:9f86…`: a salt, and a hash that only the same computer can make.

- **With the SDK,** ask `Sdk::is_this_computer` for each machine.
- **Without it,** take the text before the last colon as salt, and the system's ID for the computer: `/etc/machine-id` on Linux, and `IOPlatformUUID` of `ioreg -rd1 -c IOPlatformExpertDevice` on a Mac, in lower case. Put `huxflux computer`, the salt and the ID on three lines without one at the end. Their SHA-256 in hexadecimal is the text after the colon.
- **It is missing** if the system has no ID. A web page or a phone can't find out. Don't guess from the name, or from the address of the hub.
- **Before you open a folder,** see if it is there. Another account on the same computer may not be allowed to read it.

## Import chats from a terminal

The user may have chats that a coding agent saved on a machine before this hub was there. `GET /v1/machines/{id}/chats` lists them, and `POST /v1/import/chats` takes the ones that the user picks:

```sh
CHATS=$(ask "$HUB/v1/machines/$MACHINE/chats?harness=scripted" | jq -c .data)
jq -r '.chats[] | "\(.title)  \(.folder)"' <<< "$CHATS"
ask "$HUB/v1/import/chats" --json "$(jq -c "{machine: \"$MACHINE\", harness: \"scripted\", chats: .chats[:1]}" <<< "$CHATS")"
until ask "$HUB/v1/import/chats" | jq -e '.data[0].state == "done"'; do sleep 0.1; done
```

`features` of `GET /v1/health` has `import_chats` if the hub can do this.

- **Ask for each coding agent** in `harnesses` of the machine that is `installed`, and for each account of it. `not_supported` means that it can't list its chats, so leave it out. After `sandbox_waking`, ask again in a few seconds. The first list can take two minutes, because the machine may have to download something. After `sign_in_required`, show the message: the user has to sign in first.
- **For more,** send `next` as `after`. Dates aren't in every list, and nobody knows when a single message was sent. All have the time of the chat's last change.
- **Show those with an `agent` as imported,** and open that chat instead. Sending one again does nothing, unless the user deleted it here.
- **Send a chat as it came from the list.** With `"stay": true`, it goes on in its own folder with all that the coding agent knows of it. Offer that only with `can_stay`. Otherwise, it gets a new folder and branch with the user's next message, and its agent is told what was said.
- **It happens in the background.** `import.chat_changed`, about `import`, has the new state of one chat: `waiting`, `done` with its `agent`, or `failed` with a `problem` for the user. To try a failed one again, send it as it is in the list of imported chats, if `can_try_again` says that this can help. `code` is for programs: after `sign_in_required`, the user signs in first.
- **To search,** add `text`. It finds chats that have all of these words in their title or folder, not in what was said. An answer can have no chats and still a `next`: there is more to look through, so go on. Ask each coding agent and account on its own, and show what comes first.
- **Chats that were picked together are one import.** The answer to `POST` has its `id`. At most 200 fit in a request: send the others with this ID as `import`. `GET /v1/import/chats/imports` counts for each how many wait, are done and failed, and `GET /v1/import/chats?import=` has its chats. For more than 500, send the smallest `position` as `before`.
- **To cancel or dismiss,** send `DELETE /v1/import/chats?import=…&state=waiting`, or `state=failed`. For one chat, send `harness=…&session=…`. Those that are here already stay. `import.chat_left_out` tells other clients.

## Send a message, and not twice

A lost connection doesn't tell whether the hub got the message. So give each command a key of its own, and send the same again with the same key:

```sh
KEY="message-$(date +%s)"
FIRST=$(ask "$HUB/v1/agents/$AGENT/messages" -H "Idempotency-Key: $KEY" --json '{"text": "tools"}')
AGAIN=$(ask "$HUB/v1/agents/$AGENT/messages" -H "Idempotency-Key: $KEY" --json '{"text": "tools"}')
test "$FIRST" = "$AGAIN"
```

Save the command with its key before you send it, and delete it when an answer came. The hub remembers keys for a day. This works for every `POST`, `PUT` and `DELETE` that changes something. Uploads don't need it.

The message waits in `…/queue` until the agent takes it. Then `entry.added` puts it into the transcript, with the same ID.

### Answer one message, and react to one

To answer something in the chat, name its entry. Add `part` if the user selected some words of it:

```json
{ "text": "Yes, that one", "reply_to": { "entry": "ent_…", "part": "the second plan" } }
```

The user can answer everything that has words: what the agent said, messages, and uses of tools. The agent reads the quote before the message.

- **The message keeps the quote.** `reply_to` in the queue and in the `content` of the entry has the `text`, its `author` (missing for the agent), and whether the user selected it with `is_part`. So you can show it without loading what it is from, and it stays the same.
- **To go there,** look for the `entry` in what you have. If it is further up, load `…/transcript?around=ent_…`, and go on in both directions with `?before=` and `?after=`.
- **If `position` is missing,** the entry isn't in the chat that the user sees, because they went back to before it. Show the quote without a way to go there.

Entries have `reactions`, each with an `emoji` and `by`, which is `user` or `agent`. `PUT /v1/agents/{id}/transcript/{entry}/reactions` with `{"emoji": ["👍"]}` replaces those of the user.

- **The agent learns of them with the user's next message.** A reaction alone starts nothing and allows nothing.
- **Agents react to messages themselves,** with any coding agent. That doesn't make a chat unread.

### Pin a message, and go on from one in a second chat

`POST /v1/agents/{id}/transcript/{entry}/pin` pins an entry on all devices, and `…/unpin` takes that back. `GET /v1/agents/{id}/pins` lists them as whole entries, in the order of the chat. In the transcript, those have `pinned_at_ms`. After `entry.pinned`, or `agent.version_changed`, load the list again. To go to one, do as for [what a message answers](#answer-one-message-and-react-to-one).

A second chat can start from any entry, with the conversation up to there:

```json
{ "after": "ent_…", "files": true }
```

`POST /v1/agents/{id}/copy` answers with the `id` of the new chat. The first one goes on as if nothing had happened.

- **`after` keeps the whole turn of that entry,** because an agent can't go on from its middle. While that turn runs, it fails with `turn_running`. With `before`, the copy ends just before a message of the user, such as to send it in other words. Without both, it has all that is finished.
- **With `files`, it starts with the files of that moment** in a folder of its own. `no_saved_files` means that they weren't kept, and `machine_offline` that the computer isn't there. Offer the copy without files then. A chat without a repository has none to copy.
- **It works with every coding agent.** One that can start from an earlier moment itself does that, and the rest read the conversation again with the first message. That costs more tokens, and a very long one is shortened.
- **An entry of kind `copied`** shows where the new chat began, and `from` is the first one.

### Who wrote a message

Each message has an `author`. Its `kind` says how to show it:

| `kind` | Who | How to show it |
|---|---|---|
| `user` | The user. Nobody else ever gets this. | As today |
| `worker` | Another worker, in `agent` | With the name of that worker |
| `huxflux` | Huxflux, with news or an answer | As a note from Huxflux |
| `bot` | An agent of another system | With its `name` and `picture`, and always that it is a bot |

Load a `picture` from `/v1/files/{hash}`. The hub has checked and saved it, Show a `kind` that you don't know like a bot, and never like the user.

### Who a message is for

Without `tags`, a message goes to the worker. Say it to others with `tags`:

```json
{ "text": "Is Friday free?", "tags": [{ "kind": "bot", "bot": "…" }] }
```

| `kind` | Goes to |
|---|---|
| `worker` | The worker. Needed only together with others |
| `bot` | The bot that began this chat. Its ID is the `connection` of an agent without `started_by` |
| `user` | The user. Only bots and workers use it |

- **A tag is an ID.** Show its name in the text as you like, and send the ID in `tags`.
- **The worker isn't told** about a message that isn't for it.
- **Only the bot that began a chat can be tagged there.** It hears it as a question about its work, and may take its time. Its answer comes into the chat as a message with the bot as `author`.
- **A message with `held`** in the queue waits for the user, because a bot and a worker wrote ten messages without one. "Needs you" has the answers.

## Answer what an agent asks

Everything that waits for the user is in one list, with `answers` that are ready to send. Each has a `label` for a button, and the `method`, `address` and `body` of a request:

```sh
NEED=$(ask "$HUB/v1/needs-you" | jq -c --arg agent "$AGENT" '.data[] | select(.agent == $agent)')
jq -r '.text, .answers[].label' <<< "$NEED"
ANSWER=$(jq -c '.answers[0]' <<< "$NEED")
ask -X "$(jq -r .method <<< "$ANSWER")" "$HUB$(jq -r .address <<< "$ANSWER")" --json "$(jq -c .body <<< "$ANSWER")"
```

So you don't need to know the `kind`. Show `title`, `text` and a button for each answer, and for how long it has waited, from `since_ms`. Use the `kind` for an icon, or for a screen of your own.

- **If an answer has `inputs`,** ask the user for them first, and put each into `body` at the place that `at` names, such as `/comment`. Leave out what isn't needed and wasn't said.
- **If `body` is missing,** send none.
- **If `destroys` is true,** ask once more.
- **If `opens_page` is true,** open the `address` of the reply in the user's browser, and show its `code`.
- **Without answers,** the user has to do something elsewhere, such as sign in on the computer.

`takes` says what an input is:

| `kind` | What to show |
|---|---|
| `text`, `number` | A field |
| `choice` | Its `options`. Send the `value` of one |
| `form` | A form from a JSON Schema |
| `agent`, `machine`, `repository`, `credential` | A choice from that list of the API. Send the ID |
| `harness` | The installed harnesses of the chosen machine. Send the name |
| `new_credential` | A form for a password or key. It starts with what is `suggested`, and the user adds the `secret`. `/v1/secret-requests` says what giving it means. Never save it on the device: the [SDK](../sdk/README.md#secrets) has `send_unsaved` for it |

If you don't know the `kind` of an input that is needed, leave out that answer.

### Another system wants to connect

The kind `connect` needs a screen of your own, the one for a new connection. `GET /v1/connect-requests` has the `name` and `picture` that the system suggests, its checked `address` or none, and `ends_at_ms`.

- **Ask for the code** that the page in the user's browser shows. Never fill it in, or show one yourself.
- **Say clearly if there is no `address`.** Then nobody has checked who it is.
- **Send the name, picture, rights and `code`** to `answer_at`. `wrong_code` means that the user has another page open, or that somebody else asked.

## Turn on a browser for a worker

`"browser": "own"` in `POST /v1/access` gives a worker a browser of its own. A machine in `/v1/machines` can have a `browser_warning` in its `access`, which says what is weaker there. Show it when the user first turns this on, then send `POST /v1/browser-warning/seen`. After that, no device gets it again.

## Let a worker use the user's Chrome

The user can let one worker use a tab of its own in the Chrome where they are signed in. [009](../../plans/009-browser-control.md#the-users-browser) has the rules.

1. **Connect Chrome once** on a computer. `POST /v1/machines/{id}/chrome/code` returns a `code`, when it expires, and the folder `extension`. Tell the user to open `chrome://extensions`, turn on "Developer mode", choose "Load unpacked" with that folder, click the button of Huxflux and enter the code. `GET /v1/machines/{id}/chrome` says `connected` once that worked. Ask again after each `machine.chrome_changed`, which also comes when Chrome is closed or opened.
2. **Choose it for the worker** with `POST /v1/access`, the worker as `scope`, and `"browser": "chrome"`. It needs `"runs_in": "machine"` and `"level": "limited"`, or the answer is `chrome_refused`.
3. **Each new site is an approval** with the action `use_site`. Show its `summary` in full: it says that the worker acts in the user's name there.
4. **Show what was allowed** with `GET /v1/agents/{id}/sites`, and take one back with `DELETE` and `?site=`.

There is no live picture. The user sees the tab in their own window, where they can stop the worker or take over.

## Pages that save something

Some artifacts are pages with votes, forms or lists. The page inside never gets a token or an address of the hub. It asks your app, and your app asks the hub, which enforces who may see and change what. This works the same through the relay, and for an artifact whose home is another server.

**Your app decides whether a page may save.** The hub can't know whether the user was asked, and it doesn't believe a page that says so. Refuse every `add`, `change` and `remove` until the user has said yes for this artifact. Tell them what others will see: their name and what the page saves. Remember a yes for the artifact. After a no, don't ask again until the page is opened again.

**In a web view of your own** (Swift, Kotlin, Rust):

1. Show the page as [described](../artifacts/README.md#in-an-app), from `GET /v1/artifacts/{id}/page`. Add `agreed=true` if the user has said yes before. If the page saves something, the answer has `data` with `ask` and `headers`.
2. The web view then requests addresses that start with `ask`. Answer each yourself with status 200 and **all** of `data.headers`. What comes behind `ask` is the question: JSON in base64url, without `=`.
3. Pass the question on, and give the answer back as it is. The SDK does this, with the question about the user:

```rust
let page = hub.page_data(artifact, has_agreed);
let answer = page.answer(behind_ask).await;  // for each request
page.wants_to_save().await?;                 // somewhere else: then ask the user
page.decide(true);
```

Without the SDK, these are the questions. Send the decoded JSON as the body of `POST /v1/artifacts/{id}/data`, except for `ask`:

| `do` | Your app |
|---|---|
| `start`, `list`, `changes` | Passes it on. `changes` waits up to 20 seconds, so answer others meanwhile. |
| `ask` | Shows the question to the user, once. Answers at once with `{"result": null}` while they decide, and then with `true` or `false`. The page asks again each second. |
| `add`, `change`, `remove` | Passes it on after a yes. Otherwise: `{"error": {"code": "declined", "message": "…"}}` |
| Anything else | `{"error": {"code": "invalid", "message": "…"}}` |

If the hub can't be reached, answer with the code `unavailable`. Close the web view and the questions that wait together.

**Use only the artifact that you opened** for the address, never one from the page. `ask` is new each time and a secret of our part of the page, so don't log it.

**In an app that is a web page itself,** use `answerPage` from the [package](../../packages/common-artifacts/README.md). Its `data` sends the same questions to the hub.

**Comments** on any artifact with a home, here or elsewhere, are at `/v1/artifacts/{id}/home/comments`. If there is `next`, ask again with it as `cursor`.

## Use a workspace as localhost

A worker on another computer runs a website at port 3000 and its API at 4000. With this, both are at `localhost:3000` and `localhost:4000` on the user's own device, so sign-in, cookies and CORS work as they do there. Only a native app can do it, because a web page can't open ports. `Hub::localhost` of the [SDK](../sdk/README.md) does everything, for Swift and Kotlin too.

- **Let the user turn it on,** for one workspace. Say before that any program and website on this device can then reach these ports, as with any local development server. To only look at a page, offer a [preview](../previews/README.md), which is protected.
- **Ask which ports:** some, or all of this workspace, also those that open later.
- **Show each port with its state.** If it is taken on this device, offer the free one and say that fixed addresses in the app won't lead there. Never stop the other program. `AlreadyHere` means that the workspace is on this computer: say that nothing is needed.
- **Show that it is on,** with a button to end it. `GET /v1/localhost` lists all devices that have it on, and `localhost.opened` and `localhost.closed` say when that changes.
- **On a phone** it works only while the app is open.

Without the SDK: `POST /v1/localhost` and read the answer for as long as it should be on. It [says which ports are open](../previews/README.md#use-as-localhost). Each connection to a port here becomes one request.

```sh
WORKSPACE=$(ask "$HUB/v1/agents/$AGENT" | jq -r .data.workspace)
grep -m1 '^event: ports' < <(ask -N "$HUB/v1/localhost" --json "{\"workspace\": \"$WORKSPACE\"}")
```

## Upload a file

A file is known by the SHA-256 of its content. Say what you have, send what is missing, and then name it in a message:

```sh
printf 'Hello from my app\n' > note.txt
HASH=$(shasum -a 256 note.txt | cut -d ' ' -f 1)
ask "$HUB/v1/uploads" --json "{\"files\": [{\"hash\": \"$HASH\", \"size\": $(wc -c < note.txt)}]}"
ask -X PUT "$HUB/v1/uploads/$HASH" -H 'Content-Type: application/octet-stream' --data-binary @note.txt
ask "$HUB/v1/agents/$AGENT/messages" \
  --json "{\"text\": \"help\", \"files\": [{\"hash\": \"$HASH\", \"name\": \"note.txt\"}]}"
ask "$HUB/v1/files/$HASH" | diff - note.txt
```

Send a file larger than `max_part` in parts, with `Content-Range: bytes 0-4194303/9000000`. After a lost connection, ask `/v1/uploads` again: `received` says where to go on.

## Edit together

The user can edit a document or a page (`kind` is `markdown` or `html`) together with other people and with agents. Put [artifact-editor](../../packages/artifact-editor/README.md) in a web view. It shows the artifact, merges, and can undo. Your app carries its messages and has the buttons. Try it with the example hub:

```console
$ pnpm install --filter @common-artifacts/editor
$ pnpm --filter @common-artifacts/editor try
```

It prints an address. Open it in two windows. With `try --page`, it is a page instead of a document.

| The editor says | Your app |
|---|---|
| `connect` | Opens the stream `GET /v1/artifacts/{id}/editing` with the `query` of the message. Passes on each event: `open` as `{"type": "open", "data": …}`, and `news` the same way. When the stream ends or nothing comes for 40 seconds, `{"type": "offline"}`, with the `code` if the hub refused it |
| `send` | Posts `body` to `/v1/artifacts/{id}/editing/{to}`. Answers with `{"type": "answer", "id": …}`, and the `code` of an error |
| `keep` | Saves `unsent` on the device, or forgets it if it is `null` |
| `load` | For a page. Finds the file `path` in the newest version, and answers with `{"type": "loaded", "path": …, "url": …}`. `url` is a `data:` address, or `null`. Only for pictures, fonts and CSS |
| `state`, `selection` | Shows who is there, whether everything has arrived (`unsent`), and which buttons are on |

**With the SDK, the first four are two calls:** `hub.edit(id)` gives an object. Pass every message of the editor to `hear`, and everything from `next` to the editor. It also connects again, through the relay too.

- **Don't look into `changes` and `cursor`.** They belong to the editor.
- **The scripts of a page are off while somebody edits it.** What they make isn't there then. The message `page` says with `hasScripts` whether there are any, so that you can tell the user. What can't be edited by hand is in the [list](../../packages/artifact-editor/README.md#pages).
- **Editing goes on without a connection.** The editor asks for a new one by itself.
- **What was kept is sent without the editor,** after a restart too. Open the stream with the `document` and `editor` of `unsent`, and nothing else. If the `open` event names the same two, post `document`, `editor` and `changes` to `/v1/artifacts/{id}/editing/changes`. If not, or if the hub refuses it, offer the user the `words`. Do it before the next editor connects. Sending the same twice does no harm.
- **The hub saves a version** a minute after the last change, or when the last person leaves.

## Show errors

```sh
curl -sS -H "Authorization: Bearer $TOKEN" "$HUB/v1/agents/$MACHINE" | jq -e .error
```

Every error has a `code` for your app, which doesn't change, and a `message` for people, which you can show as it is.

| Status | What it means | What to do |
|---|---|---|
| 400 | The request is wrong | Show the message. Don't send it again |
| 401 | The token is no longer valid | Pair again |
| 403 | It isn't allowed | Show the message |
| 404 | It is gone | Load the list again |
| 409 | Something else happened first | Load it again, and let the user decide |
| 426 | The app is too old for this hub | Ask the user to update the app |
| 429 | Too many requests | Wait, then send it again with the same key |
| 500 and above, or no answer | The hub couldn't do it | Send it again with the same key, later |

## After a crash

When a part of Huxflux ends unexpectedly, the hub has a report. Nothing of it is sent to anyone, so show it and let the user decide.

- **The list** is `GET /v1/crashes`, without the logs. Follow the topic `crash`. Say what happened (`part`, `ended.text`), on which `computer` and when. `machine` is missing for the hub's own computer.
- **One report** is `GET /v1/crashes/{id}`, with the last lines of the `log` and the `panic`, if there was one. `DELETE` removes it, also on the computer where it happened.
- **One file for somebody who helps** is `GET /v1/diagnostics`: text with all reports and the end of the hub's log. Offer "Save" or "Share", and say what is in it. Secrets are taken out, but the user should read it before giving it away.
- **Messages about crashes** are the kind `crashed` of `/v1/notifications/choices`. They are on for every device unless the user turns them off.
- **When the hub's computer is gone** for ten minutes, the relay can tell phones and browsers. That is the kind `away`, for the whole hub. It is off unless the user turns it on, because many computers sleep each night. Offer it only with a relay. Once the hub is back, the message is taken back.
- **Email** is one more way under `POST /v1/notifications/devices`. Ask for the fields below, then offer "Send a test message" with `POST /v1/notifications/devices/{id}/test`. The device has the `problem` if it failed. No reply has the address or password again.

```json
{ "name": "Email", "way": "email", "address": {
    "host": "smtp.example.com", "security": "tls",
    "user": "me@example.com", "password": "…", "to": "me@example.com" } }
```

## Away from home

A [relay](../relay/README.md) connects an app with a hub that has no public address. It can read nothing, because app and hub encrypt everything between them. The requests are the same as at home.

The example hub with `--away` does this part for you: everything sent to `$AWAY` goes encrypted through a relay. Only pairing differs, because the code comes from a link that also has the hub's public key. Your app reads it from a QR code.

```sh
LINK=$(ask -X POST "$HUB/v1/remote/links" | jq -r .link)
CODE=$(sed 's/.*[?&]code=\([^&]*\).*/\1/' <<< "$LINK")
TOKEN=$(curl -sS --fail-with-body "$AWAY/v1/clients/pair" \
  --json "{\"code\": \"$CODE\", \"name\": \"My phone\"}" | jq -r .token)
ask "$AWAY/v1/agents" | jq '.data | length'
```

A real app does the encryption itself: [tunnel](../tunnel/README.md) in Rust, and the SDK later in Swift and Kotlin. Don't write your own.

## What an agent does

Write one of these words to a scripted agent in the example hub:

| Word | What happens |
|---|---|
| `help` | Lists these words |
| `slow`, `burst` | A long answer word by word, or much text at once |
| `long` | Many steps, for scrolling |
| `think`, `tools`, `plan` | Thoughts, tools of which one fails, a plan that gets done |
| `change`, `picture`, `artifact` | Changes files, shows a picture, publishes a page |
| `react` | Puts an emoji on your message |
| `permission`, `question`, `form`, `secret`, `project` | Waits for the user |
| `work` | Works for a minute, so that you can stop it |
| `fail`, `crash`, `limit` | Its turn fails, its program ends, its usage limit is reached |
| `steps` | Does what the next lines say, such as `tell Hello`, `run ls` or `pause 2000` |

Any other message gets a short answer.

## What may change

[openapi.json](./openapi.json) describes everything, and a running hub serves its own at `/v1/openapi.json`. Make your types from it.

- **Nobody uses the API yet, so until the first release anything may change.** The example data then changes in the same commit, so its history shows what apps have to follow.
- **After that, `/v1` only grows.** Ignore fields, events and kinds that you don't know, and have a plain way to show an entry whose `kind` is new.
- **IDs are text.** Don't read anything out of them.
- **Some parts stay open for more:** the `data` of events, and the `content` of entries and questions. In openapi.json, `KnownEvent`, `KnownEntry` and `KnownQuestion` have each kind that this hub sends, with a type of its own. Read the whole as `Event`, `Entry` or `Question` first. Then look at its `type` or `kind`: if you know it, read the rest too, and otherwise skip it. Never let one that you don't know stop the list.
- Tool calls and plans come from the [Agent Client Protocol](https://agentclientprotocol.com), so they can have more fields than described.

## What the SDK does

The [SDK](../sdk/README.md) takes over pairing and keys, the encryption, following events with reconnecting and `reset`, a local copy of the data, sending each command once, editing artifacts, and files that go on. It gives you the JSON that this page describes. What you show, and how, stays yours.
