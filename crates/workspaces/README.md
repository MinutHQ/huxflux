# workspaces

Repositories, and the folders agents work in, as the hub sees them. The runner does the actual work through the [version control standard](../../plans/002-server-architecture.md#version-control).

**Owns:** repositories, where a machine already has a copy, and workspaces with their state. Tables start with `workspaces`.

**Public surface**

| Item | What it does |
|---|---|
| `add_repository`, `set_repository_folder` | Add a repository by address, by a folder on a machine, or both |
| `create_workspace` | Starts preparing one. Part of starting an agent, which is where permission is checked. |
| `remove_workspace` | Unsaved changes are kept unless the user discards them |
| `react` | Handles what a runner says. A feature further right calls it and learns whether the state changed. |
| `repositories`, `workspace` | Reads |
| `work_in` | Every line the work was on, and everything that was published from it |

**Events:** `repository.added`, `repository.folder_set`, `workspace.created`, `workspace.ready`, `workspace.failed`, `workspace.line_changed`, `workspace.published`, `workspace.removing`, `workspace.removed`.

**Rules:** a worker can work directly in the user's own folder, one at a time. That needs a folder on that machine, so it never applies in a sandbox. A new workspace never gets a line that another one in the repository is on. After that, the line is whatever the machine reports. Lines and published work are only added, never removed, because the machine forgets them when a branch is deleted. A reply counts only if it answers the latest command about that workspace, from its own machine.
