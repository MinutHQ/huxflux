import { ArtifactError, type Caller } from "@common-artifacts/sdk/server"

import type { Editing } from "./editing.ts"
import { EditingError, type News, type Opening } from "./messages.ts"

const KEEP_ALIVE_MS = 15_000
const LARGEST_BODY = 8 << 20
/** Whoever is this far behind connects again. */
const WAITING = 1024
const STATUS: Record<string, number> = { invalid: 400, not_signed_in: 401, not_allowed: 403, not_found: 404, gone: 410, conflict: 409, too_large: 413, rate_limited: 429 }

export interface EditingRequest<Context = unknown> {
  request: Request
  /** Whoever you have signed in. */
  caller: Caller<Context>
  artifact: string
  /** What comes behind `/editing` in the address: nothing, `changes` or `cursor`. */
  rest: string
  /** What the others see of where this person is, such as "Mac". */
  device?: string
}

function problem(error: unknown): Response {
  const isKnown = error instanceof EditingError || error instanceof ArtifactError || (error instanceof Error && "code" in error && typeof error.code === "string")
  if (!isKnown) return Response.json({ error: { code: "internal", message: "Something went wrong here." } }, { status: 500 })
  const { code, message } = error as EditingError
  const status = error instanceof EditingError ? error.status : (STATUS[code] ?? 400)
  return Response.json({ error: { code, message } }, { status })
}

/** Answers the three requests of an editor. Check before that the request comes from your own app. */
export async function answerEditing<Context>(editing: Editing<Context>, asked: EditingRequest<Context>, onError?: (error: unknown) => void): Promise<Response> {
  const { request, caller, artifact, rest } = asked
  try {
    if (rest === "" && request.method === "GET") return await stream(editing, asked)
    if (request.method !== "POST" || (rest !== "changes" && rest !== "cursor")) return problem(new EditingError("not_found", "There is no such address.", 404))
    const body = await readBody(request)
    const seat = { artifact, document: text(body, "document"), editor: text(body, "editor") }
    if (rest === "changes") await editing.change(caller, seat, text(body, "changes"))
    else await editing.point(caller, seat, body.cursor == null ? null : text(body, "cursor"))
    return new Response(null, { status: 204 })
  } catch (error) {
    const answer = problem(error)
    if (answer.status === 500) onError?.(error)
    return answer
  }
}

async function readBody(request: Request): Promise<Record<string, unknown>> {
  const parts: Uint8Array[] = []
  let size = 0
  for await (const part of request.body ?? []) {
    size += part.length
    if (size > LARGEST_BODY) throw new EditingError("too_large", "This is too much at once.", 413)
    parts.push(part)
  }
  try {
    const body = JSON.parse(Buffer.concat(parts).toString("utf8")) as unknown
    if (body && typeof body === "object") return body as Record<string, unknown>
  } catch {
    // The same answer as for other content.
  }
  throw new EditingError("invalid", "This isn't a JSON object.", 400)
}

function text(body: Record<string, unknown>, name: string): string {
  const value = body[name]
  if (typeof value !== "string") throw new EditingError("invalid", `${name}: must be text`, 400)
  return value
}

function openingOf(query: URLSearchParams): Opening {
  const [document, editor, has] = ["document", "editor", "has"].map((name) => query.get(name) ?? undefined)
  return { ...(document && { document }), ...(editor && { editor }), ...(has && { has: new Uint8Array(Buffer.from(has, "base64")) }) }
}

async function stream<Context>(editing: Editing<Context>, { request, caller, artifact, device }: EditingRequest<Context>): Promise<Response> {
  const query = new URL(request.url).searchParams
  const encoder = new TextEncoder()
  const waiting: News[] = []
  let send = (news: News): void => void waiting.push(news)
  const { opened, leave } = await editing.open(caller, artifact, openingOf(query), device?.slice(0, 60) ?? "", (news) => send(news))
  let silence: ReturnType<typeof setInterval>
  const end = () => {
    clearInterval(silence)
    leave()
  }
  const body = new ReadableStream<Uint8Array>(
    {
      start(controller) {
        const event = (name: string, data: unknown) => controller.enqueue(encoder.encode(`event: ${name}\ndata: ${JSON.stringify(data)}\n\n`))
        const close = () => {
          send = () => undefined
          end()
          try {
            controller.close()
          } catch {
            // The other side was faster.
          }
        }
        send = (news) => {
          event("news", news)
          if (news.type === "closed" || (controller.desiredSize ?? 0) < -WAITING) close()
        }
        event("open", opened)
        for (const news of waiting) send(news)
        silence = setInterval(() => controller.enqueue(encoder.encode(":\n\n")), KEEP_ALIVE_MS)
        request.signal.addEventListener("abort", close, { once: true })
        if (request.signal.aborted) close()
      },
      cancel: end,
    },
    { highWaterMark: 0 },
  )
  return new Response(body, { headers: { "content-type": "text/event-stream", "cache-control": "no-store", "x-accel-buffering": "no" } })
}
