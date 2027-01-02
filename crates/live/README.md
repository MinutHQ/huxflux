# live

Shows a screen on this machine to the user's clients, and lets one of them use it. It doesn't know what is on the screen: today that is the [browser of an agent](../pages), and simulators can use it as they are planned in [005](../../plans/005-artifacts.md#live-sessions).

**Public surface**

| Item | What it does |
|---|---|
| `Screens` | The screens of this machine, by workspace. Answers what clients ask through the [runner](../runner) |
| `Session` | One screen. Whatever shows it says its state, picture and address here, and gets the user's inputs |
| `Session::agents_turn` | Every command of the agent holds one. It waits while a user has control |

## Rules

- **Only the newest picture is kept.** A client asks for the next one when it has shown the last, so a slow client skips pictures and nothing waits in a queue.
- **Nobody watches, nothing is taken.** `until_watched` and `until_left` say when. A client counts for 10 seconds after it asked.
- **One controls at a time, the user or the agent.** A client can always take control, also from another client. Then the agent begins nothing new. Its running command ends first, and inputs wait up to 5 seconds for that.
- **The agent waits a while, then hears why.** After the user had control, its next turn says so, because what it knows of the screen can be wrong.
- **Control ends by itself** a minute after the client with control was last heard of. That is long enough to look up a password in another app of a phone. A client that comes back later has to take it again.
- **An input that failed is never done later.** The client hears why.
- **`is_open` is also for who doesn't watch.** The runner tells the hub of each change.
- **4 views at once on a machine,** because they share its connection to the hub.
- **Nothing is saved.** A state in the database, as 005 has it for live artifacts, can be fed from `Session` once there is a kind that needs it.
