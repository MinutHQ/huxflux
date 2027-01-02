import type { FileRef } from "./files.ts"
import type { ArtifactHost } from "./host.ts"

const DAY = 86_400_000
const BATCH = 100

/** Deletes the content of files that nothing uses anymore. */
export class Trash<Context> {
  readonly #host: ArtifactHost<Context>

  constructor(host: ArtifactHost<Context>) {
    this.#host = host
  }

  /**
   * Never fails, because what the caller asked for is already done. Whatever is left stays marked in the database, and
   * the next `cleanUp` tries it again. Returns how many are gone.
   */
  async empty(files: FileRef[]): Promise<number> {
    if (files.length === 0) return 0
    const { store, files: storage, onError } = this.#host
    const results = await Promise.allSettled(files.map(async (file) => storage.delete(file)))
    const deleted = files.filter((_, index) => results[index]?.status === "fulfilled")
    for (const result of results) if (result.status === "rejected") onError?.call(this.#host, result.reason)
    try {
      if (deleted.length > 0) await store.forgetFiles(deleted)
      return deleted.length
    } catch (error) {
      onError?.call(this.#host, error)
      return 0
    }
  }

  /** Call it on a schedule, such as every hour. Two at once do no harm. */
  async cleanUp(): Promise<{ deletedFiles: number }> {
    const now = (this.#host.now?.() ?? new Date()).getTime()
    const before = new Date(now - DAY)
    const seen = new Set<string>()
    let deletedFiles = 0
    for (;;) {
      const files = await this.#host.store.markUnusedFiles({ before, limit: BATCH })
      const fresh = files.filter(({ scope, key }) => !seen.has(JSON.stringify([scope, key])))
      for (const { scope, key } of fresh) seen.add(JSON.stringify([scope, key]))
      deletedFiles += await this.empty(fresh)
      // Those that can't be deleted come up again each time.
      if (files.length < BATCH || fresh.length === 0) break
    }
    await this.#host.store.forgetDeletedArtifacts(new Date(now - 30 * DAY))
    await this.#host.data?.forgetRemovedRecords(new Date(now - 30 * DAY))
    return { deletedFiles }
  }
}
