# git

Git, following the standard in [`vcs`](../vcs). It uses the `git` program, so the user's settings, sign-ins and extensions work.

**Public surface:** `Git`.

## How it works

- A workspace is a Git worktree with its own branch.
- Work starts from the remote's version of the base branch, or from the local one if that has everything the remote has.
- The base is where the work and that branch last had the same history, so it moves when the work is updated.
- Unsaved work means files that aren't committed, or commits that no branch or tag leads to.
- Removing a workspace keeps its branch if it has commits.
- An existing branch is never taken over.
- The current branch comes from `HEAD`, which every way of renaming or switching replaces. During a rebase it is the branch that Git will return to.

## Quirks

- Only a rebase keeps its branch. During `git bisect` there is no current branch.
- Git's newer storage format, `reftable`, keeps `HEAD` in another file. It is watched too, but not tested.
- Git searches the folders above for a repository. Without the check in `git_system.rs`, a broken workspace would show another repository's changes.
- Compared with an older commit, `git diff` shows a conflict as an ordinary edit. Conflicts are read separately.
- If only the new path of a renamed file is asked for, it shows as added.
