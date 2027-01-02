# workspaces

Repositories, and the folders agents work in, as the hub sees them. The runner does the actual work through the [version control standard](../../plans/002-server-architecture.md#version-control).

**Owns:** repositories, where a machine already has a copy, workspaces with their state, and their changed files as last reported. Tables start with `workspaces`.

**Public surface**

| Item | What it does |
|---|---|
| `add_repository`, `set_repository_folder` | Add a repository by address, by a folder on a machine, or both, and with the base if it isn't the main line. Use `add_repository` of [`agents`](../agents), which brings its chats back too. |
| `check_folder_there` | Asks a machine whether a folder exists. If the machine can't say it, the answer is why. |
| `change_repository` | Its name, and the base where new work starts |
| `hide_repository` | Takes it from the list. Nothing new starts in it, and its workspaces stay. Adding its address or its folder again brings it back with its settings. Use `remove_repository` of [`agents`](../agents), which archives its chats too. |
| `create_workspace` | Starts preparing one. Part of starting an agent, which is where permission is checked. |
| `adopt_workspace` | Goes on in a folder that already has work, such as a worktree of an earlier version |
| `plan_workspace`, `begin_workspace` | For earlier work that may never go on: nothing happens on the machine until an agent has something to do |
| `plan_again` | Its place is gone: it keeps its ID, and is made again from the saved work, also on another machine |
| `remove_workspace` | Unsaved changes are kept unless the user discards them |
| `rename_line` | Names the line after the work, once and only while it is unpublished |
| `set_project_line`, `project_line`, `project_lines` | Where the finished work of a project comes together in each repository |
| `set_source_control`, `source_control` | What the user prefers in every repository: get the newest work before new work starts, and merge or rebase when updating |
| `merge_work`, `merges` | Put the work into another line, and how that ended |
| `changed_files`, `read_changes` | The list as last reported, and asking the machine to read it again |
| `set_setup_script`, `setup_script` | What makes new workspaces of a repository usable, such as installing packages |
| `set_run_script`, `run_script`, `run_script_in` | What starts the program in a workspace, such as a development server |
| `begin_setup`, `run_setup` | Runs it once when a workspace is ready, or again because the user asked |
| `setup`, `waits_for_setup` | How it did, and whether messages wait for it |
| `Rescue` | Saves work that is only on a machine that is about to go, or says why it can't |
| `Viewers` | Which workspaces apps show. Machines watch files only for those. |
| `react` | Handles what a runner says. A feature further right calls it and learns whether the state changed. |
| `repositories`, `repository`, `repository_in`, `repository_like`, `is_address`, `folder_is_used`, `workspace` | Reads |
| `shown_workspaces` | Those that an app shows now |
| `delete_saved_work`, `forget_old_work` | Deletes saved work, for the user or because its time is over |
| `work_in` | Every line the work was on, everything that was published from it, and the saved files of unfinished work |
| `workspaces_on` | Those with a folder on a machine |

**Events:** `repository.added`, `repository.changed`, `repository.removed`, `repository.folder_set`, `repository.setup_script_changed`, `repository.run_script_changed`, `source_control.changed`, `workspace.planned`, `workspace.created`, `workspace.ready`, `workspace.failed`, `workspace.line_changed`, `workspace.published`, `workspace.changes`, `workspace.browser_opened`, `workspace.browser_closed`, `workspace.processes_changed`, `workspace.shown`, `workspace.merge_changed`, `workspace.setup_changed`, `workspace.saved`, `workspace.removing`, `workspace.removed`.

**Changed files:** `workspace.changes` has only the difference: `files` to add or replace by path, and `gone`. `failure` means that the list is out of date, `delayed` that the machine looks only every few seconds. An app that goes away is remembered for ten seconds, so connecting again costs nothing. Those from before a restart of the hub are forgotten.

**The base of a repository** is where new work starts if nothing else is asked for. In a project, the project's own line comes first. It doesn't count for a copy of another workspace or for work in the user's own folder. It can name another remote, such as `upstream/main`, which is then fetched too. That remote must exist in the folder on the machine: a copy that Huxflux downloaded has only `origin`, so there it fails with `base_missing`. Pushes still go to `origin`.

**Getting the newest work first** is on by default, and `fetch_first` turns it off for a faster start or a slow connection. The newest work is then got only if the machine has no copy or not the base, or for work that goes on from elsewhere. Updating a workspace always gets it, see [workbench](../workbench/README.md).

**The run script** is only the user's, as the setup script is. It runs in a terminal that the user opens for it, see [workbench](../workbench/README.md).

**Setup:** only the user writes the script. It runs with the agent's limits, in a terminal that can be watched and closed. Never in the user's own folder. With `wait`, messages stay in the queue until it has ended. If it fails, they go on, and the state and the end of its output say why. It starts over if the machine's program restarts, so it should be safe to repeat.

**Merging:** the policy decides, as `merge_integration` for the line of the agent's own project and as `merge_main` for every other line. An agent names the exact revision, so an approval never covers later work. One merge per workspace at a time. A conflict changes nothing and lists the files.

**The line of a project** begins with the first work that is merged into it. Later work in the project starts from there. It is on the machine of that first merge, and work on other machines can't be merged into it yet.

**Earlier work:** an adopted folder is the user's. It has one worker, it is never removed, and no setup runs in it. A planned workspace has its new line already, and starts from the earlier one if that still exists. The earlier line is only read. If it can't begin, it stays planned, so the user can put things right and write again.

**Saving unfinished work:** files that aren't committed, and commits that no remote has, also on other branches, in other folders of the agent and in the stash. It comes to the hub as a file that the user can download: a Git bundle to fetch from, or an archive for a folder without a repository. It never goes to a branch, because others can see those. Each file is deleted after 30 days, as `expires_at_ms` says, or earlier by the user with `DELETE /v1/saved-work/{id}`. Ignored files aren't saved. New files over 100 MB and nested repositories can't be, and then it fails and names them.

**Bringing it back:** the hub remembers the moment of the last save. `plan_again` and the next `begin_workspace` send that and the files to the machine, which makes the same commits and unfinished files again. If the work was published later than that, its line is newer and is used instead. The files stay while they are needed for that, also after 30 days. Side branches and the stash come back only as hidden references, `refs/huxflux/saved/…`. Ignored files don't come back, so the setup script runs again. Without saved work, it starts from what was sent to its line.

**Rules:** a worker can work directly in the user's own folder, one at a time. That needs a folder on that machine, so it never applies in a sandbox. A new one can start like another workspace on the same machine was, with `copy`. A new workspace never gets a line that another one in the repository is on. It gets a number instead. After that, the line is whatever the machine reports. Lines and published work are only added, never removed, because the machine forgets them when a branch is deleted. A reply counts only if it answers the latest command about that workspace, from its own machine.
