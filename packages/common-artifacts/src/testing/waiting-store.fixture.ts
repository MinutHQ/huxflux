import { isDeepStrictEqual } from "node:util"

import type { ArtifactStore, CommentStore, RecordStore } from "../server/index.ts"
import { MemoryStore, type MemorySpace } from "./index.ts"
import { emptyState, type MemoryState } from "./memory-state.ts"

type Store = ArtifactStore & CommentStore & Omit<RecordStore, "whenRecordsChange">
export type StoreFunction = keyof Store

const pause = () => new Promise<void>((resolve) => setImmediate(resolve))
const TABLES = ["artifacts", "deleted", "keys", "files", "comments", "records", "recordPositions"] as const

/** Writes the rows that a call has changed, without looking whether someone else did the same. */
function writeRows(before: MemoryState, now: MemoryState, live: MemoryState): void {
  for (const table of TABLES) {
    const [old, changed, target] = [before[table], now[table], live[table]] as Map<string, unknown>[]
    if (!old || !changed || !target) continue
    for (const [key, row] of changed) if (!isDeepStrictEqual(row, old.get(key))) target.set(key, row)
    for (const key of old.keys()) if (!changed.has(key)) target.delete(key)
  }
  live.changes = Math.max(live.changes, now.changes)
}

/**
 * A store like a real database: each call works on what it saw when it began, and saves a moment later. `unlocked`
 * names the functions that don't wait for others, as if someone had forgotten their locks.
 */
export function waitingStore(spaces: MemorySpace[], unlocked: StoreFunction[] = []) {
  const live = emptyState()
  let queue = Promise.resolve()
  const call = async (name: StoreFunction, args: unknown[]): Promise<unknown> => {
    const before = unlocked.length > 0 ? structuredClone(live) : null
    const now = before ? structuredClone(before) : live
    await pause()
    const store = new MemoryStore(spaces, now)
    const result = await (store[name] as (...all: unknown[]) => Promise<unknown>).apply(store, args)
    await pause()
    if (before) writeRows(before, now, live)
    return result
  }
  const store = new Proxy({} as Store, {
    get: (_, name: StoreFunction) => (...args: unknown[]) => {
      if (unlocked.includes(name)) return call(name, args)
      const result = queue.then(() => call(name, args))
      queue = result.then(() => undefined, () => undefined)
      return result
    },
  })
  return { store, app: new MemoryStore(spaces, live) }
}
