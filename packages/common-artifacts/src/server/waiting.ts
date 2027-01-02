import type { RecordStore } from "./record-store.ts"

/** Something between the two systems may end a connection that says nothing for longer. */
const LONGEST_SECONDS = 50
/** With less, a client would ask all the time. */
const SHORTEST_LIMIT = 1
const LOOK_AGAIN_MS = 1000

interface Waiter {
  /** The newest position that it knows. */
  after: string
  wake: () => void
}

/** Asks the database once a second for each artifact, however many wait for it. */
export class Looks {
  readonly #waiting = new Map<string, Set<Waiter>>()

  /** Resolves when the artifact has another position than `after`. Never does if `signal` is aborted. */
  until(store: RecordStore, artifactId: string, after: string, signal: AbortSignal): Promise<void> {
    if (signal.aborted) return new Promise(() => {})
    return new Promise((resolve) => {
      const waiters = this.#waiting.get(artifactId) ?? new Set()
      const waiter = { after, wake: () => (waiters.delete(waiter), resolve()) }
      waiters.add(waiter)
      signal.addEventListener("abort", () => waiters.delete(waiter), { once: true })
      if (this.#waiting.has(artifactId)) return
      this.#waiting.set(artifactId, waiters)
      void this.#look(store, artifactId, waiters)
    })
  }

  async #look(store: RecordStore, artifactId: string, waiters: Set<Waiter>): Promise<void> {
    while (waiters.size > 0) {
      await new Promise((resolve) => setTimeout(resolve, LOOK_AGAIN_MS))
      if (waiters.size === 0) break
      // Whoever waits then finds out for themselves what is wrong.
      const newest = await store.recordPosition(artifactId).catch(() => undefined)
      for (const waiter of [...waiters]) if (waiter.after !== newest) waiter.wake()
    }
    this.#waiting.delete(artifactId)
  }
}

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

  /** If the store can tell. Call it before you look, so that nothing falls in between. */
  hear(store: RecordStore, artifactId: string): Promise<void> | undefined {
    if (this.isOver) return undefined
    return store.whenRecordsChange?.(artifactId, this.#stop.signal).catch(() => this.#pause(LOOK_AGAIN_MS))
  }

  /** Resolves when it's time to look again. `heard` is from `hear`, and `after` is the position of the last look. */
  next(heard: Promise<void> | undefined, looks: Looks, store: RecordStore, artifactId: string, after: string): Promise<void> {
    if (this.isOver) return Promise.resolve()
    const passed = this.#pause(this.#until - performance.now())
    return Promise.race([heard ?? looks.until(store, artifactId, after, this.#stop.signal), passed])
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
