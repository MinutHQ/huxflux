import { RemoteError } from "./errors"
import { loadModule } from "./module"
import type { Answer, Connection } from "../wasm/huxflux_browser"

/** Both the relay and the hub give up after ten seconds. */
const PATIENCE_MS = 20_000
const PART = 64 * 1024
/** What may wait in the browser on its way out. */
const WAITING = 1024 * 1024
/** Shorter answers are read at once, so that one that nobody reads doesn't keep a connection. */
const SHORT = 256 * 1024
const WITHOUT_CONTENT = [204, 205, 304]

export interface Target {
  relay: string
  hub: string
  key: string
  privateKey: Uint8Array
}

export interface HubRequest {
  method: string
  path: string
  headers: Headers
  content: Blob | null
  signal: AbortSignal | null
}

/** One encrypted connection to the hub, through the relay. */
export class HubSocket {
  readonly #socket: WebSocket
  readonly #connection: Connection

  private constructor(socket: WebSocket, connection: Connection) {
    this.#socket = socket
    this.#connection = connection
  }

  static async open(target: Target, signal: AbortSignal | null = null): Promise<HubSocket> {
    signal?.throwIfAborted()
    const { Connection } = await loadModule()
    const socket = new WebSocket(addressOf(target))
    socket.binaryType = "arraybuffer"
    const connection = new Connection(
      (bytes: Uint8Array<ArrayBuffer>) => socket.send(bytes),
      () => socket.close(),
    )
    socket.addEventListener("message", ({ data }) => {
      if (data instanceof ArrayBuffer) connection.receive(new Uint8Array(data))
    })
    socket.addEventListener("close", () => connection.end())
    const close = () => socket.close()
    const timer = setTimeout(close, PATIENCE_MS)
    signal?.addEventListener("abort", close)
    try {
      await opened(socket)
      await connection.open(target.privateKey, target.key)
      signal?.throwIfAborted()
      return new HubSocket(socket, connection)
    } catch (error) {
      close()
      signal?.throwIfAborted()
      throw error
    } finally {
      clearTimeout(timer)
      signal?.removeEventListener("abort", close)
    }
  }

  get isOpen(): boolean {
    return this.#socket.readyState === WebSocket.OPEN
  }

  close(): void {
    this.#socket.close()
  }

  /**
   * `done` hears whether another request can follow, once this one no longer needs the connection.
   * If not, it has to close the connection.
   */
  async send(request: HubRequest, done: (isUsable: boolean) => void): Promise<Response> {
    const { method, path, headers, content, signal } = request
    const abort = () => this.close()
    let isDone = false
    const finish = (isUsable: boolean) => {
      if (isDone) return
      isDone = true
      signal?.removeEventListener("abort", abort)
      done(isUsable)
    }
    try {
      signal?.throwIfAborted()
      signal?.addEventListener("abort", abort)
      const fields = [...headers].flat()
      if (method !== "GET" && method !== "HEAD") fields.push("content-length", String(content?.size ?? 0))
      const answering = this.#connection.request(method, path, fields, content !== null)
      let isSent = content === null
      if (content) void this.#upload(content).then((sent) => (isSent = sent), () => this.close())
      const answer = await answering
      // The hub can say no before it has everything. A new connection is faster than sending the rest.
      const whole = async () => finish(isSent && (await this.#connection.isUsable()))
      return await this.#response(answer, method, signal, whole, () => finish(false))
    } catch (error) {
      finish(false)
      signal?.throwIfAborted()
      throw error
    }
  }

  async #upload(content: Blob): Promise<boolean> {
    for (let at = 0; at < content.size; at += PART) {
      const part = new Uint8Array(await content.slice(at, at + PART).arrayBuffer())
      while (this.isOpen && this.#socket.bufferedAmount > WAITING) await sleep(5)
      if (!(await this.#connection.push(part))) return false
    }
    this.#connection.finish()
    return true
  }

  async #response(
    answer: Answer,
    method: string,
    signal: AbortSignal | null,
    whole: () => Promise<void>,
    cancel: () => void,
  ): Promise<Response> {
    const headers = new Headers()
    const fields = answer.headers()
    for (let at = 0; at + 1 < fields.length; at += 2) headers.append(fields[at] ?? "", fields[at + 1] ?? "")
    const head = { status: answer.status, headers }
    const hasContent = method !== "HEAD" && !WITHOUT_CONTENT.includes(answer.status)
    const length = headers.get("content-length")
    if (!hasContent || (length !== null && Number(length) <= SHORT)) {
      const parts: BlobPart[] = []
      for (let part = await answer.next(); part; part = await answer.next()) parts.push(part as Uint8Array<ArrayBuffer>)
      await whole()
      return new Response(hasContent ? await new Blob(parts).arrayBuffer() : null, head)
    }
    const content = new ReadableStream<Uint8Array>(
      {
        async pull(controller) {
          try {
            const part = await answer.next()
            if (part) return controller.enqueue(part)
            await whole()
            controller.close()
          } catch (error) {
            cancel()
            controller.error(signal?.aborted ? signal.reason : error)
          }
        },
        cancel,
      },
      { highWaterMark: 0 },
    )
    return new Response(content, head)
  }
}

function addressOf({ relay, hub }: Target): string {
  const address = new URL(relay)
  address.protocol = address.protocol === "http:" ? "ws:" : "wss:"
  address.pathname = `${address.pathname.replace(/\/$/, "")}/v1/connect/${encodeURIComponent(hub)}`
  return address.href
}

function opened(socket: WebSocket): Promise<void> {
  return new Promise((resolve, reject) => {
    socket.addEventListener("open", () => resolve(), { once: true })
    // A page isn't told why.
    const message = "The relay can't be reached, or the hub isn't connected to it."
    socket.addEventListener("close", () => reject(new RemoteError("relay_unavailable", message)), { once: true })
  })
}

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}
