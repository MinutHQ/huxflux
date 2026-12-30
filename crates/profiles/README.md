# profiles

Decides what agents can reach, as explained in [008](../../plans/008-access-and-sandboxes.md). The runner enforces it.

**Owns:** profiles (folders and network), and who has which one. Tables start with `profiles_`.

**Public surface**

| Item | What it does |
|---|---|
| `create_profile`, `update_profile`, `remove_profile` | The user's own profiles. The built-in one, Standard, can't be changed. |
| `set_access` | Choose how agents are limited, by default, in a project, or for one agent. Only for the user. |
| `give_access` | For an agent that is being started. An agent never gives more than it has. |
| `copy_access` | For a copy of an agent. It gets what the original has. |
| `limits_of` | What applies to an agent now, as the runner needs it |
| `access_of`, `access_in`, `profiles` | Reads. `meaning` says it in plain words, so that all apps show the same. |

**API:** `/v1/profiles` and `/v1/access`, for clients only. A scope is written as `default`, a project ID or an agent ID.

**Events:** `profile.created`, `profile.changed`, `profile.removed`, `access.changed`.

The closest choice counts: the agent's own, or else its project's, or else the default. Without any choice, agents run as a restricted process with the built-in profile. A change applies from the next turn on.
