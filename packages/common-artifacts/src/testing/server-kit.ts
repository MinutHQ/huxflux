import { sha256 } from "../format/sha256.ts"
import { same } from "./host-kit.ts"
import { Answer, type Description, type Row } from "./server-answers.ts"

type Can = "read" | "use" | "comment" | "write"

export interface TestPerson {
  /** With all scopes. Agents of this person use the same one. */
  token: string
  /** The ID of a space where this person can create artifacts, and delete them again. */
  space: string
}

/** A server that runs, and what the tests need there. Everything that they create is deleted afterwards. */
export interface ServerUnderTest {
  /** What a person would enter, such as `http://localhost:4000`. */
  address: string
  person: TestPerson
  /**
   * Must not see what the first one creates until it's shared. It can be the same space if artifacts there start
   * private. Without someone else, nothing tells whether people stay apart.
   */
  someoneElse?: TestPerson
  /** Does what the server's own dialog for sharing does, for `someoneElse`. `[]` for both takes everything away. */
  share?(artifactId: string, access: { can: Can[]; agents: Can[] }): Promise<void>
  makePublic?(artifactId: string): Promise<void>
  /** Instead of the network. */
  fetch?(request: Request): Promise<Response>
}

export interface Sending {
  /** Defaults to the first person. `null` sends no token. */
  who?: TestPerson | null
  /** `null` leaves the header out. */
  as?: "person" | "agent" | null
  headers?: Record<string, string>
  body?: NonNullable<RequestInit["body"]>
}

export interface TestFile {
  path: string
  type: string
  size: number
  sha256: string
}

const LONGEST_WAIT_SECONDS = 60
const encoder = new TextEncoder()
export const hashOf = (text: string): string => sha256(encoder.encode(text))
export const fresh = (): string => crypto.randomUUID()
export const fileOf = (path: string, content: string): TestFile =>
  ({ path, type: "text/plain", size: encoder.encode(content).length, sha256: hashOf(content) })

/** Written with spaces and an unknown field, so that a server that writes it again gets another ID. */
export const manifestOf = (title: string, files: TestFile[], more: object = {}): string =>
  JSON.stringify({ format: 1, kind: "file", title, text: "F\u00f6r alla", entry: files[0]?.path, files, later: [1, null], ...more }, null, 1)

/** Short words for what the tests do with a server. */
export class ServerKit {
  readonly server: ServerUnderTest
  readonly description: Description
  readonly api: URL
  readonly me: TestPerson
  readonly #created: { id: string; who: TestPerson }[] = []

  constructor(server: ServerUnderTest, description: Description) {
    this.server = server
    this.description = description
    this.api = new URL(description.api.replace(/\/*$/, "/"), server.address)
    this.me = server.person
  }

  get someoneElse(): TestPerson {
    if (!this.server.someoneElse) throw new Error("There must be a second person")
    return this.server.someoneElse
  }

  async #ask(request: () => Request): Promise<Answer> {
    for (;;) {
      const response = await (this.server.fetch ?? fetch)(request())
      const wait = Number(response.headers.get("retry-after"))
      if (response.status !== 429 || !(wait > 0 && wait <= LONGEST_WAIT_SECONDS)) return Answer.of(response)
      await response.body?.cancel()
      await new Promise((resolve) => setTimeout(resolve, wait * 1000))
    }
  }

  async send(method: string, path: string, sending: Sending = {}): Promise<Answer> {
    const { who = this.me, as = "person", headers = {}, body } = sending
    return this.#ask(() => new Request(new URL(path, this.api), {
      method,
      redirect: "manual",
      headers: {
        ...(who && { authorization: `Bearer ${who.token}` }),
        ...(as && { "common-artifacts-for": as }),
        ...headers,
      },
      ...(body !== undefined && { body }),
    }))
  }

  get(path: string, sending?: Sending): Promise<Answer> {
    return this.send("GET", path, sending)
  }

  post(path: string, fields: unknown, sending: Sending = {}): Promise<Answer> {
    const headers = { "content-type": "application/json", ...sending.headers }
    return this.send("POST", path, { ...sending, headers, body: JSON.stringify(fields) })
  }

  /** Follows a server to its storage once, without the token. */
  async file(path: string, sending?: Sending): Promise<Answer> {
    const answer = await this.get(path, sending)
    if (answer.status !== 307) return answer
    const place = new URL(answer.headers.get("location") ?? "", this.api)
    const isLocal = this.api.protocol === "http:"
    if (!isLocal) same(place.protocol, "https:", "the address of the storage")
    const { headers = {} } = sending ?? {}
    return this.#ask(() => new Request(place, { redirect: "manual", headers }))
  }

  /** `place` is where to send them, such as `spaces/a`. */
  async missing(place: string, hashes: string[], sending?: Sending): Promise<string[]> {
    const answer = await this.post(`${place}/missing`, { sha256: hashes }, sending)
    return answer.is(200, "asking for missing files").json<{ sha256: string[] }>().sha256
  }

  put(place: string, content: string, sending: Sending = {}): Promise<Answer> {
    return this.send("PUT", `${place}/files/${hashOf(content)}`, { ...sending, body: content })
  }

  spaceOf(who: TestPerson = this.me): string {
    return `spaces/${encodeURIComponent(who.space)}`
  }

  /** Sends the content and names it, without a version that uses it. What a person sends isn't there for their agents. */
  async upload(path: string, content: string, sending: Sending = {}): Promise<TestFile> {
    (await this.put(this.spaceOf(sending.who ?? this.me), content, sending)).is(204, "sending a file")
    return fileOf(path, content)
  }

  async tryCreate(manifest: string, key: string = fresh(), sending: Sending = {}): Promise<Answer> {
    const who = sending.who ?? this.me
    const headers = { "idempotency-key": key, ...sending.headers }
    const answer = await this.post("artifacts", { space: who.space, manifest }, { ...sending, headers })
    if (answer.status === 201) this.#created.push({ id: answer.json<Row>().id, who })
    return answer
  }

  /** An artifact with one file, `a.txt`. */
  async create(content: string = fresh(), sending: Sending = {}): Promise<Row> {
    const file = await this.upload("a.txt", content, sending)
    return (await this.tryCreate(manifestOf(fresh(), [file]), fresh(), sending)).is(201, "a new artifact").json<Row>()
  }

  /** Any artifact. A server that can't be pushed to has to have one already. */
  async sample(): Promise<Row> {
    if (this.description.features.includes("push")) return this.create()
    const [first] = await this.all<Row>("artifacts")
    if (!first) throw new Error("There must be an artifact that the person can see")
    return first
  }

  async sampleFile(): Promise<{ id: string; file: TestFile }> {
    const { id, current } = await this.sample()
    const manifest = await this.get(`${pathOf(id)}/versions/${current}`)
    const [file] = manifest.is(200, "a manifest").json<{ files: TestFile[] }>().files
    if (!file) throw new Error("The first artifact must have a file")
    return { id, file }
  }

  add({ id }: Row, basedOn: string | null, manifest: string, sending?: Sending): Promise<Answer> {
    return this.post(`${pathOf(id)}/versions`, { basedOn, manifest }, sending)
  }

  /** Adds a version with a file, and returns the artifact after it. */
  async next(row: Row, content: string = fresh(), sending?: Sending): Promise<Row> {
    const file = await this.upload("a.txt", content, sending)
    return (await this.add(row, row.current, manifestOf(fresh(), [file]), sending)).is(201, "a new version").json<Row>()
  }

  async artifact(id: string, sending?: Sending): Promise<Row> {
    return (await this.get(pathOf(id), sending)).is(200, "an artifact").json<Row>()
  }

  /** All pages of a list. */
  async all<Item>(path: string, sending?: Sending): Promise<Item[]> {
    const items: Item[] = []
    const seen = new Set<string>()
    let cursor: string | undefined
    do {
      const query = cursor === undefined ? "" : `${path.includes("?") ? "&" : "?"}cursor=${encodeURIComponent(cursor)}`
      const page = (await this.get(path + query, sending)).is(200, `the list ${path}`).json<{ items: Item[]; next?: string }>()
      items.push(...page.items)
      cursor = page.next
      if (cursor !== undefined && seen.has(cursor)) throw new Error(`${path}: the same page comes again`)
      seen.add(cursor ?? "")
    } while (cursor !== undefined)
    return items
  }

  async share({ id }: Row, can: Can[], agents: Can[] = []): Promise<void> {
    if (!this.server.share) throw new Error("There must be a way to share")
    await this.server.share(id, { can, agents })
  }

  async delete(path: string, sending?: Sending): Promise<Answer> {
    return this.send("DELETE", path, sending)
  }

  async clean(): Promise<void> {
    await Promise.allSettled(this.#created.map(({ id, who }) => this.delete(pathOf(id), { who })))
  }
}

export const pathOf = (id: string): string => `artifacts/${encodeURIComponent(id)}`
