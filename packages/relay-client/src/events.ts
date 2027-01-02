import { codeOf, refusal, RemoteError } from "./errors"
import { FrameReader, type Frame } from "./frames"
import { sleep, type HubRequest } from "./socket"

/** The hub sends at least a comment every 15 seconds. */
const SILENCE_MS = 45_000
const LONGEST_WAIT_MS = 30_000

export interface HubEvent {
  seq: number
  topic: string
  type: string
  at_ms: number
  data: unknown
}

export interface FollowOptions {
  /** The `seq` of what you loaded. Without it, only new events are sent. */
  after?: number
  /** Such as `agent` or `agent:agt_…`. Without it, everything. */
  topics?: string[]
  /** Workspaces whose changed files are kept up to date as long as you follow. */
  show?: string[]
  onEvent: (event: HubEvent) => void
  /** The hub no longer has the events in between. Load your data again and return its `seq`. */
  onReset: () => Promise<number | undefined>
  /** Whether events arrive right now. */
  onConnected?: (isConnected: boolean) => void
  signal?: AbortSignal
}

/** Sends a request on a connection of its own. */
export type SendAlone = (request: Omit<HubRequest, "content">) => Promise<Response>

/** Goes on until it is aborted, and fails only if trying again can't help. */
export async function follow(send: SendAlone, options: FollowOptions): Promise<void> {
  const { signal, onConnected } = options
  let after = options.after
  let failures = 0
  while (!signal?.aborted) {
    try {
      const answer = await request(send, options, after)
      failures = 0
      onConnected?.(true)
      for await (const frame of frames(answer)) {
        if (frame.event === "reset") {
          after = await options.onReset()
          break
        }
        const event = JSON.parse(frame.data) as HubEvent
        after = event.seq
        options.onEvent(event)
      }
    } catch (error) {
      if (signal?.aborted) return
      if (error instanceof Permanent) throw error.cause
      if (codeOf(error) === "not_secure") throw error
    }
    onConnected?.(false)
    failures += 1
    await pause(Math.min(LONGEST_WAIT_MS, 250 * 2 ** failures) * (0.5 + Math.random() / 2), signal)
  }
}

/** Marks what trying again can't change. */
class Permanent extends Error {}

async function request(send: SendAlone, options: FollowOptions, after: number | undefined): Promise<Response> {
  const query = new URLSearchParams()
  if (after !== undefined) query.set("after", String(after))
  if (options.topics) query.set("topics", options.topics.join(","))
  if (options.show) query.set("show", options.show.join(","))
  const answer = await send({
    method: "GET",
    path: `/v1/events?${query}`,
    headers: new Headers({ accept: "text/event-stream" }),
    signal: options.signal ?? null,
  })
  if (answer.ok) return answer
  const cause = await refusal(answer)
  if (answer.status < 500 && answer.status !== 429) throw new Permanent(cause.message, { cause })
  throw cause
}

async function* frames(answer: Response): AsyncGenerator<Frame> {
  const parts = answer.body?.getReader()
  if (!parts) return
  const reader = new FrameReader()
  try {
    while (true) {
      const { done, value } = await soon(parts.read())
      if (done) return
      yield* reader.read(value)
    }
  } finally {
    // Not awaited, because a connection that is stuck may never answer.
    parts.cancel().catch(() => undefined)
  }
}

/** A network that has gone away often doesn't say so. */
async function soon<T>(work: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const silence = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new RemoteError("connection_lost", "The hub is silent.")), SILENCE_MS)
  })
  try {
    return await Promise.race([work, silence])
  } finally {
    clearTimeout(timer)
  }
}

/** Ends early when the network or the user comes back. */
async function pause(ms: number, signal: AbortSignal | undefined): Promise<void> {
  const waiting = new AbortController()
  const back = new Promise<void>((resolve) => {
    const wake = () => {
      if (globalThis.document?.visibilityState !== "hidden") resolve()
    }
    const listen = { signal: waiting.signal }
    globalThis.addEventListener?.("online", wake, listen)
    globalThis.document?.addEventListener("visibilitychange", wake, listen)
    signal?.addEventListener("abort", () => resolve(), listen)
  })
  await Promise.race([sleep(ms), back])
  waiting.abort()
}
