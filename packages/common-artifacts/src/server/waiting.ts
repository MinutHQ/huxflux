import type { RecordStore } from "./record-store.ts"

/** Something between the two systems may end a connection that says nothing for longer. */
const LONGEST_SECONDS = 50
/** With less, a client would ask all the time. */
const SHORTEST_LIMIT = 1
const LOOK_AGAIN_MS = 1000

/** Waits for changes, until the time is over or nobody waits anymore. */
export class Waiting {
  readonly #until: number
  readonly #stop = new AbortController()

  constructor(seconds: number, longest = LONGEST_SECONDS, signal?: AbortSignal) {
    const allowed = Math.min(Math.max(longest, SHORTEST_LIMIT), LONGEST_SECONDS)
    this.#until = performance.now() + Math.min(seconds, allowed) * 1000
    if (signal?.aborted) this.stop()
    signal?.addEventListener("abort", () => this.stop(), { signal: this.#stop.signal })
  }

  get isOver(): boolean {
    return this.#stop.signal.aborted || performance.now() >= this.#until
  }

  stop(): void {
    this.#stop.abort()
  }

  /** Call it before you look, so that nothing falls in between. Resolves when it's time to look again. */
  next(store: RecordStore, artifactId: string): Promise<void> {
    if (this.isOver) return Promise.resolve()
    const { signal } = this.#stop
    const left = this.#until - performance.now()
    const changed = store.whenRecordsChange?.(artifactId, signal).catch(() => this.#pause(LOOK_AGAIN_MS))
    const passed = this.#pause(changed ? left : Math.min(left, LOOK_AGAIN_MS))
    return changed ? Promise.race([changed, passed]) : passed
  }

  #pause(ms: number): Promise<void> {
    const { signal } = this.#stop
    if (signal.aborted) return Promise.resolve()
    return new Promise((resolve) => {
      const timer = setTimeout(resolve, ms)
      signal.addEventListener("abort", () => {
        clearTimeout(timer)
        resolve()
      }, { once: true })
    })
  }
}
