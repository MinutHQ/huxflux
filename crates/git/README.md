# git

Git, following the standard in [`vcs`](../vcs). It uses the `git` program, so the user's settings, sign-ins and extensions work.

**Public surface:** `Git`.

## How it works

- A workspace is a Git worktree with its own branch.
- Work starts from the remote's version of the base branch, or from the local one if that has everything the remote has.
- Work can go on from an earlier branch: the new one starts at its tip, and the earlier one stays as it is. If it is gone, the work starts from the base, and if that is gone too, from the main branch.
- The base is where the work and that branch last had the same history, so it moves when the work is updated.
- Unsaved work means files that aren't committed, or commits that no branch or tag leads to.
- Removing a workspace keeps its branch if it has commits.
- An existing branch is never taken over. A new one gets a number if its name is taken here or at a remote.
- `rename_line` leaves a branch alone if any work was pushed from the workspace, if it follows a remote branch, or if someone renamed or left it.
- A merge is made without any folder, with `git merge-tree`, which needs Git 2.38. Moving the branch is the last step and the only one that others see. If the branch has nothing of its own, it just moves forward.
- Merges are made in the name that is set in Git, or as Huxflux if there is none. Hooks and signing don't apply to them.
- `update` fetches, and brings the base branch into the workspace's own. The result is made completely before the folder changes, so a conflict leaves nothing half done. A rebase makes up to 300 commits again, and leaves out merges and what the base has already. Like `git merge`, it replaces an ignored file that the base has too.
- After such a rebase, `publish` replaces the pushed branch, but only if each commit there was part of the rebase. Commits that anyone else pushed, or that were rewritten in another way, are never replaced (`behind`).
- The current branch comes from `HEAD`, which every way of renaming or switching replaces. During a rebase it is the branch that Git will return to.
- What was pushed comes from the logs of the remotes' branches, where Git notes every push, whichever program did it. A push belongs to the worktree where the commit was made, or that has the branch checked out.

- Kept copies are Git trees in the notes of the workspace, not in the repository, so no command of the user shows them. They use the repository's own objects, so only what changed takes space.
- New files over 100 MB and nested repositories are left out of a copy, and stay as they are when it is restored.
- Restoring changes neither the branch nor what is staged. It is refused in the middle of a merge or rebase.

## Work that would be lost

- `unsaved` counts whatever no remote is known to have: the files as they are now, all branches, the stash, and folders that an agent added. Unfinished files become a commit of their own that no branch in the repository has. The same files always give the same commit, so saving can be repeated.
- They go into one bundle. In it, each piece is a branch `huxflux/saved/` with the start of its commit's name. Nothing is pushed, and the repository gets no new names.
- `bring_back` makes a workspace from such bundles in another copy of the repository. The branch keeps its name if the remote's one has only older work and there is none here. Otherwise it gets a number, so nothing of others is replaced. An older state of the same workspace is replaced.
- What a remote has is known from the last fetch or push. A branch that someone deleted there since still counts.
- Files in Git LFS go as pointers only, because hooks don't run. The same is true for `publish`.

## Agents with limits

- An agent can save its work and make branches, but not change what Git runs for others: hooks, settings and links to other repositories are closed. It can still move every branch of the repository, because all workspaces share them.
- In a workspace of its own, it can't delete a branch or pack references, because that rewrites `packed-refs` for everyone. It can lock that file, because Git does so after a cherry-pick, a stash, and since 2.56 every commit.
- The user's name and address for commits are passed on. Nothing else of the user's settings is.
- `prepare_commit` finds the `pre-commit` hooks and returns a command for them. Whoever runs it must do so with the limits of the agent, because it can have written them.
- Our own Git calls never run hooks or a file monitor, and don't look into nested repositories, because an agent can write those.
- `commondir` is made in a repository that the agent works in directly. It says `.`, which is what Git assumes without it. If it were missing, an agent could make one that leads to its own hooks.

## Quirks

- A kept copy needs the objects of its commit. Git deletes those some weeks after a commit was rewritten and nothing leads to it. Restoring then fails and changes nothing.
- A push to an address that isn't one of the repository's remotes leaves no trace. Neither does one from a clone that follows a single branch, or with logs turned off.
- What is ignored is asked of Git, never worked out from `.gitignore`. A change deep inside a nested repository isn't noticed until something else changes.
- Only a rebase keeps its branch. During `git bisect` there is no current branch.
- Git's newer storage format, `reftable`, keeps `HEAD` in another file. It is watched too, but not tested.
- Git searches the folders above for a repository. Without the check in `git_system.rs`, a broken workspace would show another repository's changes.
- Compared with an older commit, `git diff` shows a conflict as an ordinary edit. Conflicts are read separately.
- If only the new path of a renamed file is asked for, it shows as added.
