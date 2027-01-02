export interface Timing {
  /** How long nobody has to change something before it becomes a version. */
  pauseMs: number
  /** People who never pause still get a version this often. */
  longestMs: number
  /** After the last one has left. Long enough for a phone that loses its connection for a moment. */
  goneMs: number
  /** How long an editor without a connection can come back with its changes. */
  keptMs: number
  /** An agent that does nothing for this long is gone, such as after a crash of what it runs in. */
  idleMs: number
}

const MINUTE = 60_000
export const TIMING: Timing = { pauseMs: MINUTE, longestMs: 10 * MINUTE, goneMs: 5000, keptMs: 60 * MINUTE, idleMs: 30 * MINUTE }

export const MOST_PEOPLE = 50
export const MOST_OPEN = 200
/** What an editor says about its cursor. */
export const LONGEST_CURSOR = 1024

const EACH_SECOND = 60
const SAVED_UP = 120
/** This many bytes count like one message. */
const BYTES = 16 * 1024

/** How much one editor sends. More than an editor that sends everything at once needs, and it can save some up. */
export class Allowance {
  #left = SAVED_UP
  #at: number

  constructor(now: number) {
    this.#at = now
  }

  take(bytes: number, now: number): boolean {
    this.#left = Math.min(this.#left + (Math.max(now - this.#at, 0) / 1000) * EACH_SECOND, SAVED_UP)
    this.#at = now
    if (this.#left < 1) return false
    this.#left -= 1 + bytes / BYTES
    return true
  }
}
