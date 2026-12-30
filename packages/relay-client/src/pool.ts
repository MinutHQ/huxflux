import { codeOf } from "./errors"
import type { HubRequest, HubSocket } from "./socket"

/** As many as browsers use for one server. Events have their own. */
const MOST = 6
/** The hub ends a connection that is idle for twenty seconds. */
const IDLE_MS = 10_000

type Line = Pick<HubSocket, "isOpen" | "close" | "send">

interface Idle {
  line: Line
  timer: ReturnType<typeof setTimeout>
}

/** Uses connections again, because each new one takes several round trips. */
export class Pool {
  readonly #open: (signal: AbortSignal | null) => Promise<Line>
  readonly #idle: Idle[] = []
  readonly #waiting: (() => void)[] = []
  #busy = 0
  #isClosed = false

  constructor(open: (signal: AbortSignal | null) => Promise<Line>) {
    this.#open = open
  }

  async send(request: HubRequest): Promise<Response> {
    await this.#turn(request.signal)
    const known = this.#take()
    if (known) {
      try {
        return await this.#sendOn(known, request)
      } catch (error) {
        // The hub can end an idle connection just as it is used. Only reading is safe to repeat.
        const isRepeatable = request.method === "GET" || request.method === "HEAD"
        if (!isRepeatable || request.signal?.aborted || codeOf(error) !== "connection_lost") throw error
      }
      await this.#turn(request.signal)
    }
    const line = await this.#open(request.signal).catch((error: unknown) => {
      this.#next()
      throw error
    })
    return this.#sendOn(line, request)
  }

  close(): void {
    this.#isClosed = true
    for (const { line, timer } of this.#idle.splice(0)) {
      clearTimeout(timer)
      line.close()
    }
  }

  #sendOn(line: Line, request: HubRequest): Promise<Response> {
    return line.send(request, (isUsable) => {
      if (isUsable && !this.#isClosed) this.#keep(line)
      else line.close()
      this.#next()
    })
  }

  #take(): Line | undefined {
    for (let idle = this.#idle.pop(); idle; idle = this.#idle.pop()) {
      clearTimeout(idle.timer)
      if (idle.line.isOpen) return idle.line
    }
    return undefined
  }

  #keep(line: Line): void {
    const timer = setTimeout(() => {
      const index = this.#idle.findIndex((idle) => idle.line === line)
      if (index !== -1) this.#idle.splice(index, 1)
      line.close()
    }, IDLE_MS)
    this.#idle.push({ line, timer })
  }

  /** Waits until there are fewer than `MOST`. Every turn ends with `next`. */
  #turn(signal: AbortSignal | null): Promise<void> {
    signal?.throwIfAborted()
    if (this.#busy < MOST) {
      this.#busy += 1
      return Promise.resolve()
    }
    return new Promise((resolve, reject) => {
      const start = () => {
        signal?.removeEventListener("abort", leave)
        resolve()
      }
      const leave = () => {
        this.#waiting.splice(this.#waiting.indexOf(start), 1)
        reject(signal?.reason as Error)
      }
      this.#waiting.push(start)
      signal?.addEventListener("abort", leave, { once: true })
    })
  }

  #next(): void {
    const start = this.#waiting.shift()
    if (start) start()
    else this.#busy -= 1
  }
}
