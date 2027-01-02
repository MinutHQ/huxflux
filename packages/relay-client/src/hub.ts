import { codeOf, refusal } from "./errors"
import { follow, type FollowOptions } from "./events"
import { loadModule } from "./module"
import { Pool } from "./pool"
import { HubSocket, type HubRequest } from "./socket"
import { load, remove, save, type Access } from "./vault"

export interface HubFetchInit {
  method?: string
  headers?: HeadersInit
  body?: Exclude<BodyInit, ReadableStream> | null
  signal?: AbortSignal | null
}

/** A hub that this browser reaches through a relay. */
export class RemoteHub {
  readonly #access: Access
  readonly #pool: Pool

  constructor(access: Access) {
    this.#access = access
    this.#pool = new Pool((signal) => HubSocket.open(access, signal))
  }

  /** The hub's public key, which names it. */
  get key(): string {
    return this.#access.key
  }

  /** This browser's own ID at the hub. */
  get client(): string {
    return this.#access.client
  }

  /** Like the browser's own `fetch`, with a path such as `/v1/agents`. It never follows redirects. */
  readonly fetch = async (path: string, init: HubFetchInit = {}): Promise<Response> => {
    if (!path.startsWith("/")) throw new TypeError("The path must start with a slash.")
    const headers = this.#headers(init.headers)
    const content = await contentOf(init.body, headers)
    const method = (init.method ?? "GET").toUpperCase()
    return this.#pool.send({ method, path, headers, content, signal: init.signal ?? null })
  }

  /** Follows events until `signal` is aborted, also after the connection was lost. */
  follow(options: FollowOptions): Promise<void> {
    const alone = async (request: Omit<HubRequest, "content">) => {
      const socket = await HubSocket.open(this.#access, request.signal)
      const headers = this.#headers(request.headers)
      return socket.send({ ...request, headers, content: null }, () => socket.close())
    }
    return follow(alone, options)
  }

  /** Takes this browser's access back at the hub, and forgets it here. */
  async disconnect(): Promise<void> {
    const remove = () => this.fetch(`/v1/clients/${this.client}`, { method: "DELETE" })
    const answer = await remove().catch((error: unknown) => {
      // The hub cuts this browser off as soon as it is removed, which can be before the answer.
      if (codeOf(error) !== "connection_lost") throw error
      return remove()
    })
    const isGone = [401, 403, 404].includes(answer.status)
    if (!answer.ok && !isGone) throw await refusal(answer)
    await this.forget()
  }

  /** Forgets the hub only in this browser. The hub still lists it until the user removes it there. */
  async forget(): Promise<void> {
    this.#pool.close()
    await remove(this.#access.key)
  }

  #headers(own: HeadersInit | undefined): Headers {
    const headers = new Headers(own)
    if (!headers.has("authorization")) headers.set("authorization", `Bearer ${this.#access.token}`)
    return headers
  }
}

async function contentOf(body: HubFetchInit["body"], headers: Headers): Promise<Blob | null> {
  if (body === undefined || body === null) return null
  const known = new Response(body)
  const type = known.headers.get("content-type")
  if (type !== null && !headers.has("content-type")) headers.set("content-type", type)
  // A file stays on the disk until its parts are sent.
  return body instanceof Blob ? body : known.blob()
}

/** Pairs with the hub of a pairing link. `name` is what the user sees in the list of apps. */
export async function pair(link: string, name: string): Promise<RemoteHub> {
  const { readLink, newKey } = await loadModule()
  const { relay, hub, key, code } = readLink(link)
  const privateKey = new Uint8Array(newKey())
  const socket = await HubSocket.open({ relay, hub, key, privateKey })
  try {
    const headers = new Headers({ "content-type": "application/json" })
    const content = new Blob([JSON.stringify({ code, name })])
    const request = { method: "POST", path: "/v1/clients/pair", headers, content, signal: null }
    const answer = await socket.send(request, () => undefined)
    if (!answer.ok) throw await refusal(answer)
    const { id, token } = (await answer.json()) as { id: string; token: string }
    const access: Access = { relay, hub, key, client: id, token, privateKey }
    await save(access)
    return new RemoteHub(access)
  } finally {
    // The hub knows this browser only on connections that are opened from now on.
    socket.close()
  }
}

/** A hub that this browser was paired with, by its key. */
export async function openHub(key: string): Promise<RemoteHub | null> {
  const access = await load(key)
  return access && new RemoteHub(access)
}
