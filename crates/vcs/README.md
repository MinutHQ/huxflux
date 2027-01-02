# vcs

The standard for version control, and plain folders. The runner uses only this, so it never needs to know whether something is Git.

**Public surface**

| Item | What it is |
|---|---|
| `VersionControl` | What a system must be able to do: download, fetch, create and remove workspaces, state, changes, the current line, what was published, and merging |
| `Capability` | What a system can do beyond that. Ask for this instead of for its name. |
| `Systems` | The systems on this machine. Finds the right one for a folder. |
| `PlainFolder` | A folder without version control, compared with a copy made at the start |

## Adding a system

1. Make a crate like [`git`](../git) that implements `VersionControl`.
2. Use the shared tests: `version_control_suite!(place)`, where `place` makes a repository with the files it is given.
3. Add it to the list in the runner, before `PlainFolder`, which accepts every folder.

If a system can't follow the standard, change the standard and check that the others still make sense. Don't work around it in the runner.

## Rules

- A failed read is an error, never "no changes".
- Work that would be lost is `unsaved_changes`, unless the user chose to discard it.
- The user's own folder is used as it is and never deleted. A folder may be deleted only if the notes say that we made it.
- A `Revision` means something only to the system it came from.
- `home` finds the repository of any folder, with its address and line. It changes nothing, and a folder without one isn't an error.
- The current line is known only from `current_line`. `line_files` says when to read it again.
- `published` holds only what was sent from this workspace, also when others send work from the same repository. An address never holds a password.
- Which files count as changed is known only from `changes`. `change_files`, `sets_rules` and `ignored` say what to watch.
- A folder with tracked files is never ignored, whatever its name.
- `merge` changes no files in a workspace, and nothing at all on a conflict or when it is interrupted. A line that is open somewhere is refused.
- `save` keeps the files as they are now, under a name. `restore` first keeps the current ones the same way, and changes nothing if a file would be lost. Neither changes the line, a commit or what is ignored.
- `copy_workspace` makes a new workspace from what was kept in another one. It has the same commits, base and changes, and needs nothing from the other one afterwards.
- `unsaved` names what would be lost with this copy, and `pack` puts it into a file. It fails rather than missing something, and lists what can't be saved.
- `bring_back` makes a workspace from such files, with the same commits and the same unfinished files.
- Creating and removing can be repeated after a crash.
