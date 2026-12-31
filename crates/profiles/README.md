# profiles

Decides what agents can reach, as explained in [008](../../plans/008-access-and-sandboxes.md). The runner enforces it.

**Owns:** profiles (folders, network and credentials), who has which one, and the user's credentials for services. Tables start with `profiles_`.

**Public surface**

| Item | What it does |
|---|---|
| `create_profile`, `update_profile`, `remove_profile` | The user's own profiles. The built-in one, Standard, can't be changed. |
| `create_credential`, `update_credential`, `remove_credential` | The user's access to a service, set up once. Its secret is never shown again. |
| `give_credential`, `take_back_credential` | Who can use one besides those whose profile has it: everyone, a project, one agent, or all in a sandbox |
| `credential_uses`, `note_turn` | Where each credential is used, and when an agent last started a turn with it |
| `credential_header` | The secret, ready to be sent. Only for the machine whose agent uses it. |
| `set_access` | Choose how agents are limited, by default, in a project, or for one agent. Only for the user. |
| `give_access` | For an agent that is being started. An agent never gives more than it has. |
| `copy_access` | For a copy of an agent. It gets what the original has. |
| `limits_of`, `limits_on`, `given_on` | What applies to an agent now, as the runner needs it, on its machine, and what a sandbox was given |
| `limits_of_sandbox`, `may_work_in` | What a sandbox with a profile can reach, and whether an agent may work in it |
| `access_of`, `access_in`, `profiles` | Reads. `meaning` says it in plain words, so that all apps show the same. |

**API:** `/v1/profiles`, `/v1/access` and `/v1/credentials`, for clients only. A scope is written as `default`, a project ID or an agent ID.

**Events:** `profile.created`, `profile.changed`, `profile.removed`, `access.changed`, `credential.created`, `credential.changed`, `credential.given`, `credential.taken_back`, `credential.removed`.

The closest choice counts: the agent's own, or else its project's, or else the default. Without any choice, agents run as a restricted process with the built-in profile. A change applies from the next turn on.

**A browser** is part of that choice, and off until the user turns it on: `{ "isolation": "restricted", "browser": true }`. It applies with every kind of limits, also without any. An agent can't give one that it doesn't have.

## Credentials

- An agent uses a credential when its profile has it. The machine then adds it to the agent's encrypted requests to the listed hosts. The agent never sees it.
- A profile with a credential also opens the hosts of that credential.
- It works only for agents with limits. Without limits, nothing stands between the agent and the network.
- The user can also give one to a single agent, a project or everyone, such as when an agent [asks for it](../agents/README.md#secrets-that-agents-ask-for). Copies of an agent don't get it.
- **Some secrets have to be inside,** such as a database password that a program reads. `variable` puts it there, also without limits and in sandboxes. The agent can read it and send it wherever it can reach, and `meaning` says so. Names such as `PATH` are refused, because they decide what runs.
- **Deleting always works and counts at once.** It also leaves every profile. Use `delete_credential` of [agents](../agents), which tells the machines too. Taking one back, or giving it a new secret, counts from an agent's next turn.
- `last_turn_at_ms` says when it could last be used. Nobody records each request, so it doesn't prove that it was.
- Secrets are saved [encrypted](../store/README.md#secrets). If the hub's key is lost, `needs_secret` says so, and agents work without the credential until the user gives it again.
