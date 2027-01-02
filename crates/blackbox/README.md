# blackbox

Saves a report on this computer when a part of Huxflux ends unexpectedly. It works without a hub and without a database, because those can be what is broken.

**Nothing is ever sent to the makers of Huxflux, and there is no setting for it.** A report only leaves this computer for the user's own hub, or as a file that the user gives to somebody.

**Owns:** the folder `crashes` in the home folder.

**Public surface**

| Item | What it does |
|---|---|
| `Blackbox` | Saves, lists and deletes the reports of one computer |
| `Blackbox::begin`, `Running` | A mark that is there while a program runs, so that the next one sees how the last one ended |
| `Starts` | Counts starts that failed, and says when the user should know |
| `watch_panics` | Remembers the message and place of a panic for the report |
| `end_of`, `is_crash` | Says in words how a process ended |
| `Hide` | Takes secrets out of text |
| `Diagnosis`, `last_lines` | The one file with everything that is known about problems |

## What a report has

Which part, when, its version, the system, the computer's name, a signal or exit code, the message and place of a panic, how often that part crashed within a day, and the last lines of the log.

**Taken out before it is saved:** the secrets that the caller knows, everything that looks like a token or key, passwords in addresses, and the name of the user's home folder. Patterns can't find every secret, so the hub does it once more with all that it has saved.

## Rules

- **There are at most 30 reports, each with at most 100 lines of the log.** The oldest go first. Of a part that crashes again and again within an hour, only five are kept.
- **Only the user can read them.**
- **A problem with a report never stops anything.** Whoever calls this goes on without one.
- **A restart of the computer is no crash,** nor is a program that was asked to stop.

## Tests

`tests/` uses real processes that are killed, and a clock that is given.
