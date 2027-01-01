# crashes

What the hub knows about parts of Huxflux that ended unexpectedly: itself, the main program, plugins, and the runners of all machines.

**Nothing is ever sent to the makers of Huxflux, and there is no setting for it.** Reports stay on the user's own computers until the user gives a file to somebody.

**Owns:** the reports that the hub collected. The table starts with `crashes`. Each computer also has its own in a folder, which [blackbox](../blackbox/README.md) looks after.

**Public surface**

| Item | What it does |
|---|---|
| `save_crash`, `delete_crash` | Keeps a report once, and removes it |
| `crashes`, `crash` | The list, the newest first, and one with its log |
| `worth_telling` | Each series of crashes that the user should hear about |
| `CrashesService` | Collects what was saved on the hub's computer, and what plugins say |
| `CrashesListener` | Takes the reports of runners, and has them deleted there too |
| `Here`, `Secrets` | What the hub gives: its folder, its log and its saved secrets |
| `routes` | Everything under `/v1/crashes`, and `/v1/diagnostics` |

**Events:** `crash.reported` and `crash.deleted`, about `crash:<id>`.

## Rules

- **Secrets are taken out twice:** on the computer where it happened, and here once more with every secret that the hub has saved. If those can't be read, the report is kept without its log.
- **A report is kept for 90 days, and 50 for each machine.** One that is deleted in an app is deleted on its computer too, also if that is away at the moment.
- **Crashes of one part within an hour belong together,** and are one message. The user hears about the hub at once, and about a runner from the third crash on. Plugins that fail are shown with the plugin, and only have a report here.
- **The diagnostics file is made when somebody asks,** from the reports and the end of the hub's log. Only the user can get it.

## Tests

`tests/` uses a real database, and real folders with reports.
