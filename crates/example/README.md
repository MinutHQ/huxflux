# example

A hub with made-up work and scripted agents, for people who build apps. It is the real hub and the real runner. Only the agents, the code hosts and the sandboxes are made up, so it needs no account and no internet. It is a program for developers and is never shipped.

| Command | What it does |
|---|---|
| `cargo run -p huxflux-example` | Starts the hub at `127.0.0.1:4700` and prints how to reach it |
| `… -- --listen 127.0.0.1:0` | At another address |
| `… -- --away` | Also starts a relay, and prints a pairing link that works through it |
| `… -- --empty` | Starts at once, without the made-up day |
| `… -- --updates` | Offers an update that works, and after that one that goes back. Look for updates again to see the second. `--updates=20` makes each step slower |
| `… -- --record crates/example/data` | Writes the example data again. Takes two minutes |
| `… -- --record crates/example/data --as-before` | The same in seconds, if the hub still does the same things in the same order |

[GUIDE.md](../hub/GUIDE.md) shows how to build a client with it.

- **It uses a new folder below the computer's temporary folder** and deletes it at the end. It also gives its agents and Git a home folder there, and none of your environment variables but `PATH`. So it never sees your own Huxflux, keys or settings.
- **Some things don't work on purpose.** "Old laptop" is never connected, "Meadow Code" wants a sign-in, and "Harbour Code" asks to wait. So an app can show `folder_unchecked` and `host_asked_to_wait`.
- **One chat has limits,** "Weather for each hike". It asks for a key that it never sees. The limits are real, so they need what this computer has for them: on Linux, `bubblewrap`. The recorded data doesn't depend on it.
- **Two chats go on working** for a while, "Test the offline maps" and "A guide for the server". So a list has something to show as `doing`, which changes every few seconds.
- **The scripted agent has four chats from a terminal** that can be imported. One is in a repository that the hub doesn't know yet, and the folder of another is gone.
- **It always starts with the same day.** What you do in it is gone when you stop it.

## Example data

`data/` has real answers of the API, for designing screens without a hub. `data/index.json` says which request each file is the answer to.

| Folder | The hub |
|---|---|
| `empty` | Just after it was installed |
| `morning` | With a few chats |
| `day` | At the end of a day: a project with a leader and workers, a worker with several pull requests, a chat that is being written now |
| `full` | With very much: all kinds of "Needs you", long names, other alphabets, a long chat, pictures, failures |

`data/events.sse` is the event stream from `morning` to `day`, exactly as the hub sends it. Load `morning`, play the events, and you get `day`. Each event has the time when it happened.

`data/steps.json` isn't for apps. It says what the recording has to wait for.

- **The data is never edited by hand.** A test makes it again and fails if it differs. Another test checks it against [openapi.json](../hub/openapi.json).
- **When the test fails** and the change is intended, record it again with `--as-before`. If that stops with an error, leave it out.
- All people, companies and repositories are made up. Keep it that way, because this repository is public.

## The story

`story/day.txt` and `story/full.txt` say what the user does and when, one step in each line. `story/agents.txt` says what the agents do when they get a message. Times, IDs and the order of events are fixed, so the same story always gives the same data.

`story/words.txt` has what an agent does in the running hub when a message starts with one of its words. Write `help` to one to see them.
