# notifications

Decides what the user's devices are told, and when. How a message gets there is up to a `Way`, such as Web Push or a webhook.

**Owns:** devices, choices, quiet hours, what was noticed already, and messages until they are taken back. Tables start with `notifications`.

**Public surface**

| Item | What it does |
|---|---|
| `add_device`, `remove_device`, `test_device` | Where notifications go |
| `choose` | What to hear about, for everything, a project or an agent |
| `set_quiet_hours` | When nothing is sent |
| `overview` | What the user has set up |
| `Way`, `Ways` | The standard for a way to send, and those that the hub has. Plugins can add more while it runs. |
| `Away` | What a relay needs to tell the user that the hub is away, and how that is taken back |
| `alarm`, `Alarm` | What is needed to tell the user without a hub that it can't start |
| `Lookers` | The chats that the user is looking at now, in any app |
| `NotificationsService` | Notices what is new and sends it. `Courier` does it one step at a time, for tests |
| `routes` | Everything under `/v1/notifications` |

**Events:** `notifications.changed` about `notifications`, and `notification_device.added`, `.changed`, `.removed` and `.tested` about `notification-device:<id>`.

## Rules

- **Everything in "Needs you" is announced once**, and so is an agent that has finished what the user gave it. The hub compares what waits now with what it noticed before. So nothing is missed while it is off, and nothing depends on the order of events.
- **What the user is looking at is never announced**, also not later. An app says which chats those are when it follows events. That a chat is open somewhere, or that its files are kept up to date, isn't enough. An app that is gone for less than three seconds only connects again.
- **What happens within five seconds is one notification.** If it is answered in that time, nothing is sent.
- **A system that wants to connect makes no sound** unless the user chooses it, because strangers can ask too.
- **Once everything in a notification is answered, it is taken back** from every device, wherever the answer came from. Some browsers don't allow messages that show nothing. An app says so with `can_take_back`.
- **Reading a chat takes its notifications back,** on every device: finished work, failures, usage limits, questions, requests for permission, and messages of bots to the user. If it is read before anything was sent, nothing is. What still waits for an answer stays in "Needs you". Tasks, projects and pull requests aren't part of a chat, so theirs stay.
- **A failure that the user dismissed** is taken back like something that was answered.
- **After a crash, one message says that Huxflux is running again.** More crashes within an hour are the same message. It has only what happened, on which computer and when: no log, no path, and no name of a project or chat. It is taken back when its reports are deleted.
- **When the hub can't start, the main program tells the user itself,** with the `Alarm` that the hub prepared. It goes to everyone who wants to hear about crashes, and not in quiet hours.
- **When the hub is away, a [relay](../relay/README.md#when-a-hub-is-gone) can say so,** if the user wants that. Only a `Way` with `prepared` can do it, where somebody else can send the message without reading it. That is Web Push. Email would need the user's password, and a webhook its secret.
- **Quiet hours postpone.** At their end, what still waits is one notification. Taking back makes no sound and is never postponed.
- **A message that fails is sent again** with the same ID, eight times at most and with longer and longer waits.
- **After a crash, a message that was on its way counts as sent.** It may be lost, but never arrives twice. What it is about is still in "Needs you".
- **A device that belongs to an app ends with the app's access**, before anything more is sent.
- **An address works like a password.** It is saved, but no reply, event or log has it.

## Add a way to send

Implement `Way` in a crate that only the hub knows, and pass it to `Hub::with_ways`. `crates/push` has three examples.

## What an app must do

The hub does the deciding, so an app has only these tasks:

1. **Add itself** with `POST /v1/notifications/devices`, at every start, because an address can change. A browser gives its push subscription, made with the `public_key` of `web_push`.
2. **Say what the user is looking at** with `looking_at=` and the agents whose chats are in front of them, when it follows events. Leave it out while the window is in the background, and after some minutes without input. Otherwise a chat left open on a computer would be silent on the phone. `show=` is something else: it only keeps changed files up to date.
3. **Show what arrives.** Decrypt the message and read its `action`. For `show`, show it under its `id`, in place of an earlier one with this ID. For `take_back`, remove the one with this ID.
4. **Clean up at every start.** Taking back can fail, above all [on an iPhone](../phones/README.md#what-phones-get). Remove the notifications about everything that isn't in "Needs you", and about chats that were read.
5. **Open or answer.** `notices` say which agent, task or pull request it is about. `answer_at` is where the answer goes, with the app's own token.

**Phones** use Web Push as well. The phone makes a P-256 key pair and a secret, and keeps both in its key store. As `endpoint` it gives an address of the [push service](../phones/README.md) that the app's publisher runs. That service passes the encrypted message on to Apple or Google, whose keys only the publisher has. It can see when a phone gets a message and its size, but not what it says. On iOS, a notification service extension decrypts it before it is shown. The service answers 404 or 410 for a phone that no longer has the app.

## Tests

`tests/` uses the real features with a clock that the test moves, and phones that write down what they hear.

## Not here yet

The app's side for phones, choices for one device only, and quiet hours for some days only.
