# watcher

Says that files changed. It knows nothing about version control, and never what a change means: a signal only says "read it again".

**Public surface**

| Item | What it does |
|---|---|
| `Watcher` | One per program. `watch` starts watching some files, `tree` a whole folder. |
| `Watch` | `changed` waits for the next change. Dropping it ends the watch. |
| `Tree` | All files below a folder, except in ignored folders. `changed` waits, `take` says which paths, or `Everything` if that isn't known. |
| `Ignore` | Asked which folders to leave out. Version control answers this. |

## How to use it

```
loop {
    let watch = watcher.watch(files).await?;   // 1. watch
    read(files);                               // 2. read
    watch.changed().await;                     // 3. wait, then start over
}
```

In this order nothing is missed, however the changes fall. Keep the old watch until the new one has begun, so that folders which both need stay watched.

## Rules

- Folders are watched, not files, because programs replace files instead of writing to them.
- If a folder doesn't exist, the closest one above it is watched until it does.
- When the OS says that it dropped events, everything counts as changed.
- A tree on Linux watches each folder that isn't ignored. Elsewhere one watch covers everything and ignored paths are dropped.
- A new folder is listed after its watch began, so files that were there first are reported too.
- When the ignore rules change, call `start_over`.
- If watching isn't possible, `watch` fails with `cannot_watch`. The caller decides what to do.

## Quirks

- If a folder further up is moved away and another one takes its place, that is not noticed. The OS reports it only to those who watch that far up.
- Tested on Linux and macOS. Windows uses the same code with the `notify` crate's support for it, but was never tried.
- macOS can also report what happened just before a watch began. That costs one more read.
