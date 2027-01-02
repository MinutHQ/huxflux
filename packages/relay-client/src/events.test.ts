import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { RemoteError } from "./errors"
import { follow, type FollowOptions, type HubEvent } from "./events"

const event = (seq: number) => `id: ${seq}\nevent: a\ndata: ${JSON.stringify({ seq, topic: "a", type: "a", at_ms: 0, data: {} })}\n\n`

/** Answers in turn. A text without an end stays open. */
function hub(answers: (Response | Error | { stays: string })[]) {
  const paths: string[] = []
  const send = (request: { path: string }) => {
    paths.push(request.path)
    const answer = answers.shift()
    if (answer instanceof Response) return Promise.resolve(answer)
    if (answer instanceof Error) return Promise.reject(answer)
    const start = (controller: ReadableStreamDefaultController) => controller.enqueue(new TextEncoder().encode(answer?.stays ?? ""))
    return Promise.resolve(new Response(new ReadableStream({ start })))
  }
  return { paths, send }
}

function start(answers: Parameters<typeof hub>[0], own: Partial<FollowOptions> = {}) {
  const { paths, send } = hub(answers)
  const events: HubEvent[] = []
  const abort = new AbortController()
  const options = { onEvent: (one: HubEvent) => events.push(one), onReset: () => Promise.resolve(50), signal: abort.signal, ...own }
  const ended = follow(send, options).then(() => "ended", (error: unknown) => error)
  return { paths, events, abort, ended }
}

describe("follow", () => {
  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => void vi.useRealTimers())

  it("goes on after the last event when the connection is lost, silent or refused for now", async () => {
    const answers = [new Response(event(4) + event(5)), new RemoteError("relay_unavailable", ""), new Response(null, { status: 503 }), { stays: event(6) }, { stays: "" }]
    const { paths, events, abort, ended } = start(answers, { after: 3, topics: ["a", "b"] })
    await vi.advanceTimersByTimeAsync(10_000)
    expect(events.map(({ seq }) => seq)).toEqual([4, 5, 6])
    expect(paths).toHaveLength(4)
    await vi.advanceTimersByTimeAsync(50_000)
    const after = (seq: number) => `/v1/events?after=${seq}&topics=a%2Cb`
    expect(paths).toEqual([after(3), after(5), after(5), after(5), after(6)])
    abort.abort()
    await vi.advanceTimersByTimeAsync(45_000)
    expect(await ended).toBe("ended")
  })

  it("goes on from what was loaded after a reset", async () => {
    const { paths } = start([new Response("event: reset\ndata: {}\n\n"), { stays: "" }], { after: 3 })
    await vi.advanceTimersByTimeAsync(1000)
    expect(paths).toEqual(["/v1/events?after=3", "/v1/events?after=50"])
  })

  it("ends when trying again can't help", async () => {
    const content = JSON.stringify({ error: { code: "not_paired", message: "Pair again." } })
    const { paths, ended } = start([new Response(content, { status: 403 })])
    await vi.advanceTimersByTimeAsync(60_000)
    expect(await ended).toMatchObject({ code: "not_paired", message: "Pair again." })
    expect(paths).toHaveLength(1)
    expect(await start([new RemoteError("not_secure", "")]).ended).toMatchObject({ code: "not_secure" })
  })
})
