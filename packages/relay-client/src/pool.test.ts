import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { RemoteError } from "./errors"
import { Pool } from "./pool"
import type { HubRequest } from "./socket"

const request = (method = "GET", signal: AbortSignal | null = null): HubRequest => ({
  method,
  path: "/v1/health",
  headers: new Headers(),
  content: null,
  signal,
})

/** Lines that answer when a test says so. */
function lines() {
  const opened: { isOpen: boolean; answer: (error?: Error) => void }[] = []
  const pool = new Pool(() => {
    const line = {
      isOpen: true,
      answer: (_?: Error) => {},
      close: () => (line.isOpen = false),
      send: (_: HubRequest, done: (isUsable: boolean) => void) =>
        new Promise<Response>((resolve, reject) => {
          line.answer = (error) => {
            done(!error)
            if (error) reject(error)
            else resolve(new Response())
          }
        }),
    }
    opened.push(line)
    return Promise.resolve(line)
  })
  return { pool, opened }
}

const settle = () => vi.advanceTimersByTimeAsync(0)
const lost = () => new RemoteError("connection_lost", "gone")

describe("Pool", () => {
  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => void vi.useRealTimers())

  it("uses a connection again, but not after it was idle for long", async () => {
    const { pool, opened } = lines()
    for (let count = 0; count < 3; count += 1) {
      const answer = pool.send(request())
      await settle()
      opened[0]?.answer()
      await answer
    }
    expect(opened).toHaveLength(1)
    await vi.advanceTimersByTimeAsync(10_000)
    expect(opened[0]?.isOpen).toBe(false)
    void pool.send(request())
    await settle()
    expect(opened).toHaveLength(2)
  })

  it("opens at most six, and the others wait for their turn", async () => {
    const { pool, opened } = lines()
    const answers = Array.from({ length: 7 }, () => pool.send(request()))
    await settle()
    expect(opened).toHaveLength(6)
    opened[3]?.answer()
    await answers[3]
    await settle()
    opened[3]?.answer()
    await answers[6]
    expect(opened).toHaveLength(6)
  })

  it("forgets a request that was aborted while it waited", async () => {
    const { pool, opened } = lines()
    const answers = Array.from({ length: 6 }, () => pool.send(request()))
    const abort = new AbortController()
    const waiting = pool.send(request("GET", abort.signal))
    const next = pool.send(request())
    abort.abort()
    await expect(waiting).rejects.toThrow()
    await settle()
    opened[0]?.answer()
    await answers[0]
    await settle()
    opened[0]?.answer()
    await expect(next).resolves.toBeInstanceOf(Response)
  })

  it("repeats only reading, and only if the connection was an old one", async () => {
    for (const [method, isRepeated] of [["GET", true], ["POST", false]] as const) {
      const { pool, opened } = lines()
      const first = pool.send(request())
      await settle()
      opened[0]?.answer()
      await first
      const second = pool.send(request(method))
      const outcome = second.then(() => "answered", () => "failed")
      await settle()
      opened[0]?.answer(lost())
      await settle()
      expect(opened).toHaveLength(isRepeated ? 2 : 1)
      opened[1]?.answer()
      expect(await outcome).toBe(isRepeated ? "answered" : "failed")
    }
    const { pool, opened } = lines()
    const fresh = pool.send(request())
    await settle()
    opened[0]?.answer(lost())
    await expect(fresh).rejects.toThrow("gone")
    expect(opened).toHaveLength(1)
  })

  it("gives the turn back when no connection can be opened", async () => {
    const open = vi.fn(() => Promise.reject(lost()))
    const pool = new Pool(open)
    for (let count = 0; count < 8; count += 1) await expect(pool.send(request())).rejects.toThrow("gone")
    expect(open).toHaveBeenCalledTimes(8)
  })
})
