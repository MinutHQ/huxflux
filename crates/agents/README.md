# agents

Agents, their turns, queued messages and questions. This is where "is it working?" and "what happens to my message?" are decided.

**Owns:** agents, turns, messages, questions and the transcript. Tables start with `agents`.

**Public surface**

| Item | What it does |
|---|---|
| `create_agent` | Starts a worker with its own workspace, and with its first message if there is one. For an agent, the policy decides. |
| `send_message` | Saves a message for the next turn, or puts it into the running one |
| `set_reactions`, `react` | Emoji on an entry, from the user and from the agent |
| `cancel_message` | Takes a message out of the queue |
| `stop_agent` | Ends the current turn, or gives up what a usage limit interrupted |
| `archive_agent`, `restore_agent` | Puts a chat away and brings it back |
| `pin_entry`, `pins` | Entries that the user wants to find again, up to 100 in each chat. A copy has its own |
| `pin_agent` | Keeps a chat at the top of lists |
| `delete_agent` | Deletes a chat with its workspace |
| `set_archiving`, `change_archiving`, `archiving` | What the hub does by itself when a chat is done: archive it once its pull request is merged, and stop what it left running. Both are off by default. `PUT /v1/archiving` replaces both, and `PATCH` leaves alone what it doesn't name. |
| `work_merged`, `work_goes_on` | [pulls](../pulls) says that an agent has no open pull request left, or has one again |
| `add_repository`, `remove_repository` | Takes a repository from the list and archives its chats, or adds it and brings them back |
| `answer_question` | The user's answer to a question from the agent |
| `answer_secret`, `waiting_secrets`, `waits_for_secret` | The user's answer to an agent that asks for a password or key, and who waits for one |
| `delete_credential` | Deletes a credential, and tells all machines, so that programs that are running can't use it anymore |
| `answer_approval` | Allows or refuses what an agent asked permission for, and tells the agent |
| `fetch_file` | Gets a file from the agent's machine for the user, without asking the agent |
| `tell_agent` | Passes on news from the hub itself, such as a failed check |
| `rename_agent`, `set_naming` | The user's own name for an agent, and how the others are named |
| `set_new_chats`, `new_chats` | The coding agent and settings of the user's new chats that name none |
| `harness_settings` | What a new agent can be set to, before its program has started. From the last agent with the harness, also one on another machine. `known` says which setting is the plan mode and which the fast mode. |
| `set_favourite_models`, `favourite_models` | The models that the user wants to find first |
| `set_settings` | Chooses the model, effort, permission mode and whatever else the harness offers. Only the user can. Leaders use `choose_for_worker`. |
| `set_limits`, `check_room` | How many workers of a project work at once, how many tokens it may use, and if it is paused |
| `limits`, `tokens_of_project`, `busy_workers` | The limits, and what is used of them |
| `agents_of`, `tokens_of_connection`, `go_on_for` | What was started for an outside agent, what it used, and going on after its rights changed |
| `turn_result`, `user_message` | How the last turn of an agent went, and proof that the user wrote something |
| `change_repository` | Moves one that started in the wrong repository, as long as it has no changes. It keeps its conversation. |
| `continue_elsewhere` | For an agent whose machine, sandbox or workspace is gone. It goes on in a new place, on any machine that can get its repository. |
| `leave_machine` | The files of a machine are gone, so its agents get their workspaces again there |
| `change_harness` | Continues with another coding agent from the next turn |
| `choose_for_worker` | A leader chooses the harness, model and effort of a worker, with a reason |
| `set_choices`, `choices`, `choices_in` | Which harnesses and models leaders can choose, the default and the user's advice, for everything or one project |
| `choice_for`, `check_planned`, `offers` | What a new worker gets, if a plan is possible, and the list for a leader |
| `commands` | The commands and skills that a message to an agent can start with, where the list is from and how old it is |
| `switch_cost` | How much a harness would have to read again after such a change |
| `answer_limit` | At a usage limit: wait, stop waiting or try now |
| `copy_agent` | Starts another worker that goes on from some moment of this one's conversation |
| `import_agent` | Adds an agent with a conversation from an earlier version, or from a harness outside of this hub |
| `agent_with_session`, `is_kept` | The agent that goes on with a conversation of a harness, and whether the user still has an agent |
| `mark_read`, `mark_unread` | How far the user has read a chat, the same on every device |
| `dismiss_failure` | The user has seen that a turn failed, and leaves it like that |
| `reading`, `readings` | Whether a chat is unread, for one or for all of them |
| `go_back` | Returns to just before an earlier message, with the files if the user wants that |
| `open_version` | Returns to a version that the user left, such as to undo `go_back` |
| `UsageService` | Continues agents when their limit resets |
| `AgentsListener` | Handles what runners report about workspaces and agents |
| `reach`, `access` | What its programs can reach, for the machine and for people. The choice is in [`profiles`](../profiles). |
| `agent`, `agents`, `agents_in_list`, `last_turns`, `waiting_messages`, `open_questions`, `transcript`, `turns`, `points`, `versions`, `files`, `settings`, `naming`, `is_active`, `quiet_since` | Reads |

**Events**, all about `agent:<id>`: `agent.created`, `agent.renamed`, `agent.settings_changed`, `agent.commands_changed`, `agent.harness_changed`, `agent.limit_changed`, `agent.going_back`, `agent.going_back_failed`, `agent.version_changed`, `agent.file_changed`, `agent.tokens_used`, `agent.context_changed`, `agent.reading_changed`, `agent.failure_dismissed`, `agent.archived`, `agent.restored`, `agent.pinned_changed`, `agent.deleting`, `agent.deleting_failed`, `agent.deleted`, `message.sent`, `message.changed`, `turn.changed`, `entry.added`, `entry.changed`, `entry.text`, `entry.reactions`, `question.asked`, `question.answered`, `question.withdrawn`, `secret.asked`, `secret.answered`. `naming.changed` is about `naming`, `archiving.changed` about `archiving`, `new_chats.changed` about `new_chats`, `favourite_models.changed` about `favourite_models`, and `choices.changed` about `choices` or `project:<id>`.

## Rules

- An agent has at most one active turn. The database enforces it.
- Every change to a turn goes through `next` in `agents_turn.rs`. A report that doesn't fit, such as the end of a turn that has ended, is skipped and recorded.
- `Activity` is worked out from the active turn and the machine's connection. It is never saved, so it can't be out of date.
- When a turn ends, for whatever reason, the next message in the queue starts a new one in the same transaction.
- A message is delivered once the machine confirms it. Until then, it is waiting.
- **The four `entry.…` events are enough to keep a transcript up to date,** messages included. Only after `agent.moved` and `agent.version_changed` it has to be loaded again.
- **An answer has to fit the question,** or it is refused and the question stays open. Otherwise the agent would wait forever for one that its machine didn't understand.
- If a turn ends before the agent received the message that started it, that message is `failed`, or `cancelled` if the user stopped the turn. It is not tried again, or a broken start would repeat forever. Other messages return to the queue.
- Settings are named and listed by the harness. No name or value is known here. A choice applies from the next turn that is sent, and the turn fails if the harness doesn't accept it.
- The list of settings comes from the running program. Before an agent's first turn, `settings` shows the list of another agent with the same harness and machine and says so.
- A message that tells an agent the user's answer has `approval` set, and one with news has `about`. Both are from the hub, and must never count as the user's own words.
- A message keeps its files, and gives the agent's machine access to them. It can also be only files.
- Images that an agent shows are moved to the [file storage](../files). The transcript has their hash.
- Agents can write to the agents they started and to the one that started them. They can stop only those they started. A leader reaches everyone in its project.
- Only leaders and outside agents start agents. One that a leader starts is a worker in the same project, and gets the leader's own rules.

## Unread chats

- A chat becomes unread when a turn finishes or fails, and when the agent asks a question or for permission. Not for each line, not for the user's own messages, and not for a turn that the user stopped.
- **A worker in a project isn't unread by itself,** because its leader reads it. Only the user's own mark makes it so. `has_news` still says that something happened.
- **How far it was read is the number of an event,** as in `seq` of every read, live event and entry. So the end of a turn counts too, although it isn't an entry. If a turn ends just after an app said what it had shown, the chat stays unread.
- **Marking as read never goes back,** so it can come twice, late or from two devices in any order. A number that is too large counts as the end of the chat.
- **Marking as unread** doesn't change how far it was read. A device that had opened the chat before can't undo it by a late message.
- What was asked and is answered or withdrawn no longer makes a chat unread. Reading a chat answers nothing, so a question stays in "Needs you".
- Chats from before this existed, imported ones and copies start as read. Going back to another moment also marks the chat as read.
- **An app** marks a chat as read when the user opens it, and when something arrives while it is on the screen. It doesn't do so only because a chat with `marked_unread` is still shown. The first entry with a larger `seq` than `read_to` is where the new part begins.
- A dismissed failure is dismissed for that turn only, so the next one is listed again. A usage limit can't be dismissed, because it needs a choice.
- `agents` and `readings` take as many queries for thousands of chats as for one. `tests/many_agents.rs` counts them.

## Archive and deletion

- **Archiving stops what runs and keeps everything:** the conversation, the queue and the workspace. Nothing starts until the chat is restored. What a usage limit interrupted is given up.
- To the rest of the hub, an archived agent is gone: `is_active` is false. So it isn't in "Needs you", hears no news, and a project misses it if it was the leader.
- **A message from the user restores it.** Agents and outside agents are refused with `agent_archived`.
- **A repository that is added again brings its chats back,** but only those that were archived because it was removed. It is known by its address, or by its folder on that machine.
- **With `archive_merged`, a chat is archived when its pull request is merged,** whoever did that, as long as no other one is open. If it works at that moment, it ends its turn first. It stays if that turn fails or is stopped, if it has more messages in the queue, or if it is pinned. So do chats of a project, of a leader and of an outside agent, because only the user can write to an archived chat.
- **With `stop_programs`, archiving also stops what the chat left running:** what its agent and its scripts started, and what is left of closed terminals. Open terminals stay. If the machine is off, it does that later, unless the chat works again by then.
- Archived chats are a list of their own, `GET /v1/agents?archived=true`. A pin stays in the archive.
- **Deleting goes step by step, and the conversation goes last.** The turn ends, then the machine removes the workspace, then the chat is deleted. Until then it is archived with `is_deleting`, also while the machine is off.
- **The machine refuses if work would be lost,** unless the user gave that up with `discard_changes`. Then the chat stays in the archive, and `agent.deleting_failed` says why. `GET /v1/workspaces/{id}/unsaved` shows it before.
- What was said is also deleted from the event log, and files that only this chat used go a day later. A row called "Deleted chat" stays for what names it, such as tasks and artifacts, and so do the tokens it used. Artifacts, pull requests and agents that it started stay. What the coding agent itself saved on its machine isn't touched.

## Outside agents

- `Caller::Outside` starts workers within the [rights](../access) of its connection, and reaches only those that it started itself.
- **An agent keeps the connection that it was started for, and passes it on to those that it starts.** So a leader can't use a machine, a harness or a repository that the outside agent wasn't given. Workers and tokens of all of them count together.
- When the tokens are used up, no turn starts, whoever asks. The user can give more.
- `user_message` never finds its messages, so they can't be the reason for a permission.
- It answers the forms of its own workers. It allows something only if the user passed that on, and only once at a time.
- One that the user has muted, in a chat or everywhere, can't write, answer or start anything there. Its work goes on.

### Answers and reactions

- **`reply_to` keeps a copy of the words that it answers,** so the quote stays when its entry is far up or in a version that the user left. Its `position` is looked up with each read.
- The agent reads the quote in front of the message, each line marked with `>`. It never becomes part of the user's own text, so `user_message` can't find the agent's words in it.
- **Only the user can answer like this.** Nobody checks that a selected part was said, because apps show Markdown in another form.
- An answer is never a command, because nothing can come before one.
- **The user's emoji reach the agent with the next message from the user,** each once. If that message is lost, they come with the one after it. They start no turn and are no permission.
- An agent knows no IDs of messages, so its tool `react` finds one by some of its words.

### Who wrote a message

- **Each message has an `author`:** `user`, `worker`, `huxflux` or `bot`. The hub sets it from the key that was used, and never from what a message says. A bot has its name and picture with it, as they were when it wrote.
- **The agent is told in one short line before the text:** `[Helper, a bot, not the user]`. It is part of the new message, so what the agent read before stays the same and its prompt cache keeps working.
- **Every line of a bot starts with `>`,** in a new message and in a handover. So no line in it can look like the start of a message of the user or of Huxflux. Apps get the text as it was written.
- An author that this hub can't read counts as Huxflux, and never as the user.

### Who a message is for

- **Tags are IDs:** of a bot, or "the worker" or "the user". Without one, a message is for the worker. Names count only in the last words of a worker, such as `@Helper` or `@you`, in a chat that a bot began. Code and quotes don't count.
- **A message for others goes straight into the conversation.** The worker never gets it, also not after a handover.
- **Only the bot that began a chat can be tagged there.** It follows that work, so it hears what is written to it. A bot never tags another one. `@user` in its words shows them to the user too.
- **After ten messages between outside agents and a worker, the next one waits** for the user. A message of the user, a finished task or a merged pull request starts the count again. What waits is in the database, so a restart lets nothing through.
- **What is written to a bot waits for its answer.** `waiting_for_bots` has it, and `answer_words` ends it. `words_for_bot` is all that a bot gets to see: the message that tags it, and nothing else of the chat. An answer goes to who asked.

## Conversations from an earlier version

- `import_agent` saves the whole conversation at once, with one `agent.created`. Its turns count as `copied`, so nobody is notified and nothing in them is the user's permission.
- In the folder that it had, the agent goes on with the harness's own session. If that is gone, it gets everything handed over, as after any lost session.
- Elsewhere, it gets a new folder with the user's first message, and everything is handed over. An entry of kind `copied` without a `from` tells it that it moved.

## When the place where it works is gone

- The agent and its workspace keep their IDs, so tasks, pull requests and links still lead to them. The workspace is planned again, and made once there is something to do.
- Its files come back as [`workspaces`](../workspaces/README.md) saved them. Its conversation is on the hub, so the whole of it is handed over, as after a change of harness. That is read again, which costs tokens.
- **The harness's own session isn't copied.** Its file holds whatever tools returned, so it can hold passwords too.
- A turn that no machine had begun waits for the new place and comes once. One that had begun is lost, and the user is told.
- `continue_elsewhere` refuses with `still_there` while the old place exists, so that no work is left behind.

## What leaders can choose

- Only settings with the ACP category `model` or `thought_level` are open to them, whatever the harness calls them. `category_of` decides. So a permission mode can't get through under another name.
- `check_choice` runs where every start by an agent passes. The user's own choices for an agent aren't limited.
- A usage limit is known from the agents that it holds up with the same account on the same machine.
- **A leader chooses only among the accounts that the user allowed,** and by default only its own one. It sees their names, and nothing about the others.

## Accounts

- An agent has a harness and an [account](../machines/README.md#accounts) of it. `change_harness` changes one or both.
- Another account counts from the next message, never during a turn. Each account has its own conversation in the harness, so it gets what was said since handed over. `switch_cost` says what that costs in tokens.
- At a usage limit, [attention](../attention) offers the other accounts of the same harness that aren't at theirs. Huxflux never changes the account by itself.
- On another machine, the agent gets that machine's default, because accounts belong to one.

## Secrets that agents ask for

- An agent asks with the tool `ask_for_secret`, also as `hux ask_for_secret`: what, why and for which hosts. For anything else, such as an email address, it asks a normal question.
- The user's answer goes to `/v1/secret-requests/{id}/answer` and into a credential, never into a message, an event or an error. The agent hears only ready, refused or later.
- **The request is only a suggestion.** Hosts, header and who gets it are what the user sends. The agent's words are cleaned of marks that hide something, and an app has to show them as the agent's. Using a saved credential never changes its hosts.
- **Nothing is promised that isn't true.** With full access to a machine, or in a sandbox that can't add it from outside, only a secret that programs read can be given, and the answer says why. In a sandbox, it is for all who work there, because they can't be kept apart.
- The turn after the answer has it. The runner replaces the program for that and goes on with the same conversation, because what a program trusts is set when it starts. A running sandbox has it within seconds.
- **Deleting counts at once:** the machine stops adding it to requests, also in open connections. If the machine is away, that waits until it is back. What programs could read can't be taken back, so the user has to change it at the service.
- Asking again for the same changes nothing, and after a no it is refused. Five can wait at once.
- **A website's login isn't typed for the agent.** It controls the same browser, so it could read the password from the page. The user can take over the browser and sign in.

## Limits of a project

- They are checked in the transaction that starts the work, so several starts at the same time can't exceed them.
- A worker counts while it has a turn or a message that starts one. The leader doesn't count.
- The number of workers limits what leaders start and write to, and what the user starts in the project. A message from the user to a worker always goes through.
- While a project is paused or has used its tokens, no turn starts, for the leader either. Turns that run go on, and messages wait.
- Tokens count for the project the agent was in at that time. Those read from the provider's prompt cache are counted apart and don't use up the limit. What a harness doesn't report can't count, see [usage](../usage).

## Changing harness

- Each harness that an agent used has a row with its session, its settings and the newest entry it knows. Before a turn, everything newer is handed over. So a new harness gets all of it, and an earlier one gets what it missed.
- What was said is handed over word for word, in a block before the user's message, which stays as it was written. Each tool call is one line. What it returned is in a file next to the attached files.
- The text is at most 240 KB, about 60,000 tokens. Beyond that, the agent's oldest replies are only in the file. The user's messages always stay, however long they are.
- If a turn fails before the agent says anything, the handover may be lost, so it is sent again.
- If the harness no longer has its session, the turn starts again in a new one, once, with everything handed over. A notice in the conversation says so. If this shows only after the turn started, that turn fails and the next message starts the new session.
- `switch_cost` adds the length that the harness itself reported and an estimate for the handover, at four bytes per token. It doesn't include the harness's own instructions, and nothing is known about the price.
- A command can't be the first message after a change, see below.

## Commands of the harness

- A message can run a command or skill of the harness, such as `/review the diff`. `AsCommand` in the message says if it is one, and that is decided once, when it is sent. The transcript and the queue show what the user typed, with `command` set.
- **Only the user can run one.** The text of another agent, an outside agent or the hub is always text, whatever it starts with. Otherwise it would be a way around permissions.
- `if_known` is for an app that only passes on what was typed: `/review` runs if it is in the list, and `/home/me` is text. `always` is for one that was chosen from the list. If the agent doesn't have it when its turn comes, the turn fails and the agent gets nothing.
- **The list is of this moment.** Each harness of an agent has its own, kept while nothing runs. Before the first start, `commands` shows the list of the last agent with the same harness, machine and repository, or else with the same harness and machine but without what is marked as from a repository. `from` and `seen_at_ms` say so. Nothing is started to find out, because a start can run hooks of the user and needs a login.
- **A command always starts a turn of its own,** also with `this_turn`, because agents don't look for commands in a running turn.
- **Nothing comes before a command, so it can't bring a handover.** If the harness still has to read the conversation, the command is refused with `command_too_early`, and the user sends another message first.
- Old commands in a handover are never at its start, so they don't run again.
- A chat is named after what the command does, such as "Code review".

## Files in a message

A message names a file as `@src/main.rs`, or `@"with spaces.md"`. An app finds names with [`workbench`](../workbench/README.md). The transcript keeps what was typed, and the agent gets only the path. The machine looks for the file when the agent gets the message, not when it was sent.

## Going back

- The user can go back to just before any message that started a turn. That message leaves the conversation too, so that it can be sent in other words.
- **Nothing is deleted.** What was there until then becomes a version, and any version can be opened again. Its turns are only hidden. Everything that reads the conversation leaves hidden turns out, also proof of what the user wrote.
- **Files are a choice.** The machine keeps them as they were at the start of each turn, and once more before it changes them. The conversation changes only when the machine is done, and stays as it is if that fails. Meanwhile the agent starts nothing.
- Commits, branches and what others see are never undone.
- **What a harness knows belongs to one version.** Its session goes away with the version that was left and returns with it. If the harness can, the next turn goes on from the end of an earlier turn in a new session. That keeps the prompt cache. Otherwise the conversation is handed over, as after a change of harness.
- Messages in the queue stay and are sent afterwards. What a usage limit interrupted is given up.

## Copies

- The user can copy an agent up to just before any message, with the whole turn of any entry, or as it is now. A turn that still runs is left out, and so are the queue and the task. The original doesn't notice.
- A copy is a worker in the same project, on the same machine, with the same harness, settings and policy. It always has a workspace of its own.
- **Files are a choice.** It starts with the files of that moment, also those that aren't committed, or anew from the same base. What is ignored, such as `.env`, isn't copied.
- **The conversation is copied, not shared,** so either can be deleted. Turns with `copied` are no work of its own: nobody is notified about them, and what the user wrote in them is no permission for the copy. The machine has no files of them, so going back to one leaves the files alone.
- It never uses the session of the original. If the harness can, it goes on from the end of a turn in a new session, which keeps the prompt cache. Otherwise the conversation is handed over.
- An entry of kind `copied` marks where it began. From it, the agent reads one short text in its first turn: the folder in the conversation belongs to someone else.

## Usage limits

- When the user's plan with a harness is used up, the turn fails, the queue waits and the user is asked. Files that begin with `agents_usage` have this. `agents_limits` is about projects.
- **Wait:** it continues by itself, a minute after the time that the harness gave. That time can be missing. Then the user can't choose this, and nothing is guessed.
- **Another harness:** `change_harness` continues at once.
- **Give up:** `stop_agent`. The next message in the queue starts.
- If the agent had done nothing in the turn yet, it gets the same message again. Otherwise the hub writes "Continue.", so that nothing is done twice.
- What was interrupted is one row. Removing it and starting the turn are one transaction, so it continues once, also after a restart of the hub.
- If the limit is reached again, the user is asked again.

## Names

- An agent has a name at once: the one it was given, the start of its first message, or `Ticket ABC-123` if that is only a link. Where it came from is stored.
- A model is then asked at fixed moments: after the first message, after the first turn, and after each later turn with a new message. A message that is only a ticket or a file waits for the first turn. Only the last answer counts.
- It is a request of its own, so the agent's conversation and cache stay as they are. Its tokens are counted in `naming`, with a limit per agent.
- The user's own name stays until they turn automatic names on again.
- The branch is named with the agent. It gets one better name, with the first name from a model, the harness or the user, while it is unpublished. The folder never moves.

## Tests

`tests/any_order.rs` plays 150 random games between a user, an agent and a machine that loses its connection and restarts. No message may be lost, repeated or out of order, and an agent that works is never shown as idle. A failure prints the seed and the steps.

## Not here yet

What happens to agents and workspaces when their machine is removed.
