# profiles

Decides what agents can reach, as explained in [008](../../plans/008-access-and-sandboxes.md). The runner enforces it.

**Owns:** profiles (folders, network and credentials), who has which one, and the user's credentials for services. Tables start with `profiles_`.

**Public surface**

| Item | What it does |
|---|---|
| `create_profile`, `update_profile`, `remove_profile` | The user's own profiles. The built-in one, Standard, can't be changed. |
| `create_credential`, `update_credential`, `remove_credential` | The user's access to a service, set up once. Its secret is never shown again. |
| `credential_header` | The secret, ready to be sent. Only for the machine whose agent uses it. |
| `set_access` | Choose how agents are limited, by default, in a project, or for one agent. Only for the user. |
| `give_access` | For an agent that is being started. An agent never gives more than it has. |
| `copy_access` | For a copy of an agent. It gets what the original has. |
| `limits_of` | What applies to an agent now, as the runner needs it |
| `limits_of_sandbox`, `may_work_in` | What a sandbox with a profile can reach, and whether an agent may work in it |
| `access_of`, `access_in`, `profiles` | Reads. `meaning` says it in plain words, so that all apps show the same. |

**API:** `/v1/profiles`, `/v1/access` and `/v1/credentials`, for clients only. A scope is written as `default`, a project ID or an agent ID.

**Events:** `profile.created`, `profile.changed`, `profile.removed`, `access.changed`, `credential.created`, `credential.changed`, `credential.removed`.

The closest choice counts: the agent's own, or else its project's, or else the default. Without any choice, agents run as a restricted process with the built-in profile. A change applies from the next turn on.

**A browser** is part of that choice, and off until the user turns it on: `{ "isolation": "restricted", "browser": true }`. It applies with every kind of limits, also without any. An agent can't give one that it doesn't have.

## Credentials

- An agent uses a credential when its profile has it. The machine then adds it to the agent's encrypted requests to the listed hosts. The agent never sees it.
- A profile with a credential also opens the hosts of that credential.
- It works only for agents with limits. Without limits, nothing stands between the agent and the network.
- Secrets are saved [encrypted](../store/README.md#secrets). If the hub's key is lost, `needs_secret` says so, and agents work without the credential until the user gives it again.
