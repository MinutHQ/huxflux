import type { FileRef, StoredFile } from "../server/files.ts"
import type { Caller } from "../server/people.ts"
import type { FinishResult, NewUpload, NewVersion } from "../server/store.ts"

/** Someone who sent a file, or is about to use it. */
interface Holder {
  personId: string
  byAgent: boolean
  at: Date
}

export interface FileRow extends StoredFile {
  state: "unfinished" | "ready" | "unused"
  holders: Holder[]
}

const holderOf = (caller: Caller, at: Date): Holder =>
  ({ personId: caller.person.id, byAgent: caller.actingAs === "agent", at })
const refOf = ({ scope, key }: FileRef): FileRef => ({ scope, key })

/** The part of the memory store that knows which files there are and who sent them. */
export class FileIndex {
  readonly #rows: Map<string, FileRow>
  readonly #isInVersion: (key: string) => boolean

  constructor(rows: Map<string, FileRow>, isInVersion: (key: string) => boolean) {
    this.#rows = rows
    this.#isInVersion = isInVersion
  }

  start({ caller, file, sha256, at }: NewUpload): void {
    this.#rows.set(file.key, { ...file, sha256, size: 0, state: "unfinished", holders: [holderOf(caller, at)] })
  }

  finish(file: FileRef, size: number): FinishResult {
    const row = this.#rows.get(file.key)
    if (row?.state !== "unfinished") return "expired"
    const same = this.ready(file.scope, row.sha256)
    if (same) {
      same.holders.push(...row.holders)
      row.state = "unused"
      return "duplicate"
    }
    row.size = size
    row.state = "ready"
    return "kept"
  }

  ready(scope: string, sha256: string): FileRow | undefined {
    const fits = (row: FileRow) => row.scope === scope && row.sha256 === sha256 && row.state === "ready"
    return [...this.#rows.values()].find(fits)
  }

  isHeldBy(row: FileRow, caller: Caller): boolean {
    const isForAgent = caller.actingAs === "agent"
    return row.holders.some((held) => held.personId === caller.person.id && (held.byAgent || !isForAgent))
  }

  keep(row: FileRow, caller: Caller, at: Date): void {
    const holder = holderOf(caller, at)
    const others = row.holders.filter((held) => held.personId !== holder.personId || held.byAgent !== holder.byAgent)
    row.holders = [...others, holder]
  }

  missing({ files, missing }: NewVersion): string[] {
    const cleanedUp = files.filter((file) => this.#rows.get(file.key)?.state !== "ready")
    return [...missing, ...cleanedUp.map((file) => file.sha256)]
  }

  /** From now on, the version keeps these files. So deleting the version deletes them. */
  use(files: StoredFile[], personId: string): void {
    for (const file of files) {
      const row = this.#rows.get(file.key)
      if (row) row.holders = row.holders.filter((held) => held.personId !== personId)
    }
  }

  markUnused(before: Date, limit: number): FileRef[] {
    for (const row of this.#rows.values()) {
      const isRecent = row.holders.some((held) => held.at >= before)
      if (!isRecent && !this.#isInVersion(row.key)) row.state = "unused"
    }
    return [...this.#rows.values()].filter((row) => row.state === "unused").slice(0, limit).map(refOf)
  }

  /** Those of a version that was just deleted. Whatever someone else is about to use stays. */
  release(keys: Iterable<string>): FileRef[] {
    const released: FileRef[] = []
    for (const key of keys) {
      const row = this.#rows.get(key)
      if (row?.state !== "ready" || row.holders.length > 0 || this.#isInVersion(key)) continue
      row.state = "unused"
      released.push(refOf(row))
    }
    return released
  }

  forget(files: FileRef[]): void {
    for (const file of files) {
      if (this.#rows.get(file.key)?.state !== "ready") this.#rows.delete(file.key)
    }
  }
}
