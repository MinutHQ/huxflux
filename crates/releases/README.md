# releases

Gets new versions of Huxflux, checks who made them, and keeps them beside each other. The hub, the main program and runners on other machines all use it.

**Owns:** `programs` in the folder for data.

```
programs/
  versions/1.4.0/{huxflux,hux}   every version in its own folder
  current -> versions/1.4.0      what a service and the user's PATH lead to
  attempt.json                   a change that is going on, or was interrupted
  before.db                      the database from before that change
  outcome.json                   how the last change went
```

**Public surface**

| Item | What it does |
|---|---|
| `Source` | Finds the newest version of a channel, and checks its signature |
| `Programs` | Adds a version from a source or an archive, replaces a damaged one, makes one current, deletes old ones, and keeps the notes about a change |
| `Release` | What was signed: the version, what is new, and an archive for each kind of computer |
| `Order` | What the hub asks the process that started it |
| `trial` | How long a new version is tried before it is kept |
| `running`, `running_program` | The version of this program, and where it is |

## What is released

`<place>/server-<channel>/release.json`, with a signature in `release.json.sig`. The signature is one of minisign, and can be wrapped in Base64 as the program that signs the desktop app does. An archive is a `.tar.gz` with `huxflux` and `hux`.

## Rules

- **Only what the makers signed is used.** The signature covers the hash of each archive, so the server and the network need no trust. The channel is signed too.
- **A version is used only after it ran once** with `--version` and said the right number.
- **`current` changes in one step,** so there is always a program to start.
- **An older program reads newer descriptions,** so whatever is added to `Release` must be optional.
- In debug builds, `HUXFLUX_TEST_VERSION` and `HUXFLUX_TEST_PROGRAM` let a script stand in for a version, and `HUXFLUX_TEST_TRIAL` says for how many seconds a new one is tried.

## Tests

`tests/` downloads from a real server with a key of its own.
