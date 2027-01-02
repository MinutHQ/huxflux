import { createHandler, type Action } from "../server/index.ts"
import { memoryHost } from "../testing/index.ts"
import { createClient, discover, type ClientOptions, type Home } from "./index.ts"

type Answering = (request: Request) => Response | undefined | Promise<Response | undefined>

const scopes: Action[] = ["read", "use", "comment", "write"]
const signIn = (id: string) => ({ person: { id, name: id }, system: { id: "acme", name: "Acme" }, scopes })
export const HOME = "https://memory.example"

/** A home, and a network that leads to it. A test can put something in between. */
export class Net {
  readonly host = memoryHost({
    spaces: [{ id: "team/1", name: "Team", fileScope: "s", members: ["u-ada", "u-kim"] }],
    tokens: { "ada-token": signIn("u-ada"), "kim-token": signIn("u-kim") },
  })
  readonly #handler = createHandler(this.host)
  /** Each request that was sent. */
  readonly seen: { method: string; url: string; token: string | null; headers: Headers }[] = []
  readonly waits: number[] = []
  /** Answers instead of the home, if it returns something. */
  instead: Answering = () => undefined
  /** Gets the answer of the home, and can throw as if the connection was lost. */
  after: (answer: Response, request: Request) => Response | Promise<Response> = (answer) => answer

  readonly fetch = async (address: string, init: RequestInit): Promise<Response> => {
    const request = new Request(address, init)
    if (request.redirect !== "manual" || request.credentials !== "omit") throw new Error("Only follow and send what is wanted")
    const { method, url, headers } = request
    this.seen.push({ method, url, headers, token: headers.get("authorization") })
    const other = await this.instead(request.clone())
    if (other) return other
    if (new URL(url).origin !== HOME) throw new TypeError(`There is no server at ${url}`)
    return this.after(await this.#handler(request), request)
  }

  async home(change: Partial<Home> = {}): Promise<Home> {
    return { ...await discover("memory.example", this), ...change }
  }

  async client(options: Partial<ClientOptions> = {}) {
    const wait = async (ms: number) => { this.waits.push(ms) }
    const home = await this.home()
    return createClient({ home, fetch: this.fetch, token: "ada-token", actingAs: "person", wait, ...options })
  }
}

export const page = (content: string, title = "Sales") => ({ title, text: "Sales.", files: [{ path: "index.html", content }] })
export const json = (value: unknown, status = 200, headers = {}) => Response.json(value, { status, headers })
export const why = (attempt: Promise<unknown>): Promise<string> => attempt.then(
  () => "nothing went wrong",
  (error: { code?: string; why?: string }) => error.code ?? error.why ?? String(error),
)
export const textOf = (content: ReadableStream<Uint8Array>) =>
  new Response(content as ReadableStream<Uint8Array<ArrayBuffer>>).text()
