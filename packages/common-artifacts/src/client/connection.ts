import { ArtifactError, type ErrorCode } from "../errors.ts"
import { apiAddress, elsewhere, entered } from "./address.ts"
import type { Home } from "./discover.ts"
import { ConnectionError } from "./errors.ts"
import { ask, bytesOf, isRedirect, jsonOf, type Fetch } from "./exchange.ts"
import { Reader } from "./untrusted.ts"

/** Gives the token for one home. `Session` does this for a sign-in with OAuth. */
export interface TokenSource {
  /** `rejected` is one that the home doesn't accept anymore. If there is no other, return the same. */
  token(address: string, rejected?: string): Promise<string>
}

export interface ClientOptions {
  home: Home
  /**
   * The only way to the network. If you connect for users of a server, it has to refuse addresses that aren't public
   * at the moment of connecting. See `isPublicAddress`.
   */
  fetch: Fetch
  /** One that the person has made in the settings of the home, or a `Session`. Without it, only public artifacts can be read. */
  token?: string | TokenSource
  /**
   * For whom the answers are. **Never give an agent anything that you got as `person`,** also not from a copy. An
   * agent always works for the one person whose token this is.
   */
  actingAs: "person" | "agent"
  /** The name that the home shows for the agent. */
  agent?: string
  /** How often to try if the home doesn't answer. 4 if you leave it out. */
  attempts?: number
  /** For tests. */
  wait?(ms: number): Promise<void>
}

export interface Sent {
  json?: unknown
  body?: Blob
  headers?: Record<string, string>
  signal?: AbortSignal
}

const CODES: ErrorCode[] = [
  "invalid", "not_signed_in", "not_allowed", "not_found", "gone", "conflict", "missing_files", "too_large", "invalid_range",
  "rate_limited", "internal",
]
const BY_STATUS: Record<number, ErrorCode> = {
  400: "invalid", 401: "not_signed_in", 403: "not_allowed", 404: "not_found", 410: "gone", 413: "too_large", 416: "invalid_range", 429: "rate_limited",
}
const MOST_JSON = 16 << 20
const TIMEOUT = 30_000
const LONGEST_WAIT = 60

const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms))

/** Whether the same request can succeed later. All requests of the protocol can be repeated without harm. */
const isPassing = (error: unknown): error is ConnectionError | ArtifactError =>
  (error instanceof ConnectionError && error.why === "unreachable") ||
  (error instanceof ArtifactError && ["internal", "rate_limited"].includes(error.code))

/** Sends requests to one home, for one person or their agent. */
export class Connection {
  readonly server: URL
  readonly #api: URL
  readonly #options: ClientOptions
  readonly #audience: Record<string, string>

  constructor(options: ClientOptions) {
    this.#options = options
    this.server = entered(options.home.address)
    // The description may have been saved, so it's checked again.
    this.#api = apiAddress(this.server, options.home.api)
    const { actingAs, agent } = options
    this.#audience = {
      "common-artifacts-for": actingAs,
      ...(actingAs === "agent" && agent && { "common-artifacts-agent": encodeURIComponent(agent.replace(/\p{Cs}/gu, "")) }),
    }
  }

  async pause(ms: number): Promise<void> {
    await (this.#options.wait ?? pause)(ms)
  }

  async #authorization(rejected?: string): Promise<string | undefined> {
    const { token: source } = this.#options
    if (source === undefined) return undefined
    const token = typeof source === "string" ? source.trim() : await source.token(this.server.origin, rejected)
    // The error of `fetch` for this would have the token in it.
    if (!/^[\x21-\x7e]+$/.test(token)) throw new ArtifactError("not_signed_in", "This isn't a token.")
    return token
  }

  /** Tries again while the home can't be reached. */
  async #patiently<Result>(run: () => Promise<Result>, signal?: AbortSignal): Promise<Result> {
    const { attempts = 4, wait = pause } = this.#options
    for (let attempt = 1; ; attempt++) {
      try {
        return await run()
      } catch (error) {
        signal?.throwIfAborted()
        const seconds = error instanceof ArtifactError ? (error.details.retryAfterSeconds ?? 0) : 0
        if (!isPassing(error) || attempt >= attempts || seconds > LONGEST_WAIT) throw error
        await wait(Math.max(seconds * 1000, 500 * 2 ** attempt))
        signal?.throwIfAborted()
      }
    }
  }

  async #once(method: string, address: URL, { json, body, headers, signal }: Sent, isLong: boolean): Promise<Response> {
    const send = async (token: string | undefined) => {
      const signals = [...(signal ? [signal] : []), ...(isLong ? [] : [AbortSignal.timeout(TIMEOUT)])]
      return ask(this.#options.fetch, address, {
        method,
        headers: {
          ...this.#audience,
          ...(json !== undefined && { "content-type": "application/json" }),
          ...headers,
          ...(token !== undefined && { authorization: `Bearer ${token}` }),
        },
        ...(json !== undefined && { body: JSON.stringify(json) }),
        ...(body && { body }),
        ...(signals.length > 0 && { signal: AbortSignal.any(signals) }),
      })
    }
    const token = await this.#authorization()
    const response = await send(token)
    if (response.status !== 401 || token === undefined) return response
    const other = await this.#authorization(token)
    if (other === token || other === undefined) return response
    await response.body?.cancel().catch(() => undefined)
    return send(other)
  }

  async #refusal(response: Response): Promise<Error> {
    const { status } = response
    if (isRedirect(response)) return new ConnectionError("redirected", "The server sends to another address, which isn't allowed.")
    const code = BY_STATUS[status] ?? (status >= 500 ? "internal" : undefined)
    let problem: Reader | null = null
    try {
      problem = new Reader(jsonOf(await bytesOf(response, 1 << 20)), this.server, "problem")
    } catch (error) {
      // Something in front of the home may have answered instead.
      if (code === undefined) return error as Error
    }
    const named = CODES.find((known) => known === problem?.value("code")) ?? code
    if (!named) return new ConnectionError("wrong_answer", `The server answers with status ${status}.`)
    const seconds = Number(response.headers.get("retry-after"))
    const missing = problem?.texts("sha256") ?? []
    const updatedBy = problem?.author("updatedBy")
    return new ArtifactError(named, messageOf(problem?.value("detail"), named), {
      ...(seconds > 0 && { retryAfterSeconds: seconds }),
      ...(named === "missing_files" && { sha256: missing }),
      ...(problem?.has("current") && { current: problem.hash("current") }),
      ...(updatedBy && { updatedBy }),
    })
  }

  /** `path` has to be made with `pathOf`. */
  async #ok(method: string, path: string, sent: Sent, isLong = false): Promise<Response> {
    const response = await this.#once(method, new URL(path, this.#api), sent, isLong)
    if ([200, 201, 204, 304].includes(response.status)) return response
    throw await this.#refusal(response)
  }

  async json(method: string, path: string, sent: Sent = {}): Promise<{ status: number; headers: Headers; value: unknown }> {
    return this.#patiently(async () => {
      const { response, bytes } = await this.#read(method, path, sent, MOST_JSON)
      const { status, headers } = response
      return { status, headers, value: status === 304 || status === 204 ? undefined : jsonOf(bytes) }
    }, sent.signal)
  }

  async bytes(path: string, most: number, sent: Sent = {}): Promise<Uint8Array> {
    return this.#patiently(async () => (await this.#read("GET", path, sent, most)).bytes, sent.signal)
  }

  async #read(method: string, path: string, sent: Sent, most: number) {
    const response = await this.#ok(method, path, sent)
    return { response, bytes: await bytesOf(response, most) }
  }

  async put(path: string, body: Blob, signal?: AbortSignal): Promise<void> {
    await this.#patiently(async () => {
      const response = await this.#ok("PUT", path, { body, ...(signal && { signal }) }, true)
      await response.body?.cancel().catch(() => undefined)
    }, signal)
  }

  /** Straight to the storage of the home. No token goes there. */
  async putElsewhere(address: string, headers: Record<string, string>, body: Blob, signal?: AbortSignal): Promise<void> {
    const place = elsewhere(this.server, address)
    await this.#patiently(async () => {
      const response = await ask(this.#options.fetch, place, { method: "PUT", headers, body, ...(signal && { signal }) })
      await response.body?.cancel().catch(() => undefined)
      if (isRedirect(response)) throw new ConnectionError("redirected", "The storage sends to another address, which isn't allowed.")
      if (response.status >= 500) throw new ConnectionError("unreachable", "The storage has a problem right now.")
      if (!response.ok) throw new ConnectionError("wrong_answer", `The storage refuses the file with status ${response.status}.`)
    }, signal)
  }

  /** The start of a file. A home may send its client to its storage once, which doesn't get the token. */
  async stream(path: string, signal?: AbortSignal): Promise<ReadableStream<Uint8Array>> {
    return this.#patiently(async () => {
      const first = await this.#once("GET", new URL(path, this.#api), signal ? { signal } : {}, true)
      const response = first.status === 307 ? await this.#follow(first, signal) : first
      if (response.status === 200) return response.body ?? new Blob([]).stream()
      throw first === response
        ? await this.#refusal(response)
        : new ConnectionError(response.status >= 500 ? "unreachable" : "wrong_answer", "The storage doesn't return the file.")
    }, signal)
  }

  async #follow(response: Response, signal?: AbortSignal): Promise<Response> {
    const location = response.headers.get("location")
    await response.body?.cancel().catch(() => undefined)
    if (location === null) throw new ConnectionError("wrong_answer", "The server doesn't say where the file is.")
    return ask(this.#options.fetch, elsewhere(this.server, location), { method: "GET", ...(signal && { signal }) })
  }
}

/** Written by a server that nobody has checked. */
function messageOf(detail: unknown, code: ErrorCode): string {
  const text = typeof detail === "string" ? detail.replace(/[\p{Cc}\p{Cf}\p{Cs}]+/gu, " ").trim().slice(0, 1000) : ""
  return text || `The server answers "${code}".`
}
