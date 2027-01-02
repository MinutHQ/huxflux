import { beforeEach, describe, expect, it } from "vitest"

import { ArtifactError } from "../../errors.ts"
import { sha256 } from "../../format/index.ts"
import type { MemoryHostOptions } from "../../testing/index.ts"
import { createArtifacts, createHandler, type Action } from "../index.ts"
import { ada, adaHerself, all, kimHerself, newHost, page, refusal } from "../server.fixture.ts"

const system = { id: "acme", name: "Acme agents" }
const signIn = (person: typeof adaHerself, scopes: Action[] = all) => ({ person, system, scopes })
const tokens = {
  ada: signIn(adaHerself), kim: signIn(kimHerself), reader: signIn(adaHerself, ["read"]),
}

let parts: ReturnType<typeof newHost>
let handler: ReturnType<typeof createHandler>

function start(options: Partial<MemoryHostOptions<unknown>> = {}) {
  parts = newHost({ tokens, ...options })
  handler = createHandler(parts.host)
}
beforeEach(() => start())

interface Options {
  token?: string | null
  headers?: Record<string, string>
  body?: BodyInit
}

const send = (method: string, path: string, { token = "ada", headers = {}, body }: Options = {}) =>
  handler(new Request(`https://memory.example/common-artifacts/v1/${path}`, {
    method,
    headers: {
      ...(token !== null && { authorization: `Bearer ${token}` }),
      "common-artifacts-for": "person",
      ...headers,
    },
    ...(body !== undefined && { body }),
  }))

const hashOf = (text: string) => sha256(new TextEncoder().encode(text))
const manifestOf = (title: string, text = "hello") => JSON.stringify({
  format: 1, kind: "file", title, text: "a", entry: "a",
  files: [{ path: "a", type: "text/plain", size: text.length, sha256: hashOf(text) }],
})
/** Any answer. Each has some of these. */
interface Json {
  id: string
  me: string
  current: string
  code: string
  next: string
  items: Json[]
  basedOn: string | null
  by: { person: { name: string } }
  updatedBy: { person: { id: string }; agent: { id?: string; name: string } }
  access: unknown
  features: unknown
}
const bodyOf = async (answer: Response) => await answer.json() as Json
const codeOf = async (answer: Response) => [answer.status, (await bodyOf(answer)).code]

async function create(title = "1", options: Options = {}): Promise<Json> {
  await send("PUT", `spaces/team/files/${hashOf("hello")}`, { ...options, body: "hello" })
  const body = JSON.stringify({ space: "team", manifest: manifestOf(title) })
  const answer = await send("POST", "artifacts", { ...options, body, headers: { "idempotency-key": title, ...options.headers } })
  expect(answer.status).toBe(201)
  return bodyOf(answer)
}

describe("a push from another system", () => {
  it("sends the files that are missing, then the manifest", async () => {
    const asked = await send("POST", "spaces/team/missing", { body: JSON.stringify({ sha256: [hashOf("hello")] }) })
    expect(await bodyOf(asked)).toEqual({ sha256: [hashOf("hello")] })
    const early = await send("POST", "artifacts", {
      body: JSON.stringify({ space: "team", manifest: manifestOf("1") }), headers: { "idempotency-key": "1" },
    })
    expect([early.status, await bodyOf(early)]).toMatchObject([409, { code: "missing_files", sha256: [hashOf("hello")] }])
    const made = await create()
    expect(made).toEqual({
      id: made.id, space: "team", title: "1", kind: "file", current: sha256(new TextEncoder().encode(manifestOf("1"))),
      updatedAt: "2027-01-04T09:30:00.000Z", access: { can: all, agents: ["read", "write"], visibleTo: "private" },
      updatedBy: { person: { id: made.me, name: "Ada" } }, owner: { id: made.me, name: "Ada" }, me: made.me,
      url: `https://memory.example/a/${made.id}`,
    })
    const manifest = await send("GET", `artifacts/${made.id}/versions/${made.current}`)
    expect(await manifest.text()).toBe(manifestOf("1"))
  })

  it("can be repeated, and says who was faster", async () => {
    const { id, current } = await create()
    const push = (basedOn: string | null, title: string, token = "ada") =>
      send("POST", `artifacts/${id}/versions`, { token, body: JSON.stringify({ basedOn, manifest: manifestOf(title) }) })
    const repeated = await send("POST", "artifacts", {
      body: JSON.stringify({ space: "team", manifest: manifestOf("1") }), headers: { "idempotency-key": "1" },
    })
    expect([repeated.status, (await bodyOf(repeated)).id]).toEqual([200, id])
    parts.host.store.share(id, "u-kim", all)
    const next = await bodyOf(await push(current, "2", "kim"))
    const late = await bodyOf(await push(current, "3"))
    expect(late).toMatchObject({ status: 409, code: "conflict", current: next.current, updatedBy: { person: { name: "Kim" } } })
    expect(late.updatedBy.person.id).toBe(next.me)
    expect((await push(null, "3")).status).toBe(409)
    expect((await push(null, "2")).status).toBe(200)
    const versions = await bodyOf(await send("GET", `artifacts/${id}/versions`))
    expect(versions.items.map((version: Json) => [version.basedOn, version.by.person.name])).toEqual([[current, "Kim"], [null, "Ada"]])
  })

  it("is refused if something is wrong with the request", async () => {
    const key = { "idempotency-key": "k" }
    const wrong: [string, string, Options][] = [
      ["POST", "artifacts", { body: JSON.stringify({ space: "team", manifest: manifestOf("1") }) }],
      ["POST", "artifacts", { headers: key, body: "{" }],
      ["POST", "artifacts", { headers: key, body: "[]" }],
      ["POST", "artifacts", { headers: key }],
      ["POST", "artifacts", { headers: key, body: JSON.stringify({ space: "team" }) }],
      ["POST", "artifacts", { headers: key, body: JSON.stringify({ space: "team", manifest: {} }) }],
      ["POST", "artifacts", { headers: key, body: JSON.stringify({ space: "team", manifest: "{}" }) }],
      ["POST", "spaces/team/missing", { body: JSON.stringify({ sha256: [1] }) }],
      ["PUT", `spaces/team/files/${hashOf("a")}`, { body: "b" }],
      ["GET", "me", { headers: { "common-artifacts-for": "Person" } }],
      ["GET", "me", { headers: { "common-artifacts-for": "agent", "common-artifacts-agent": "%" } }],
    ]
    for (const [method, path, options] of wrong) {
      expect(await codeOf(await send(method, path, options)), JSON.stringify(options)).toEqual([400, "invalid"])
    }
    const huge = { body: `"${"a".repeat(7 << 20)}"`, headers: key }
    expect(await codeOf(await send("POST", "artifacts", huge))).toEqual([413, "too_large"])
    const said = { body: "a", headers: { "content-length": String(51 << 20) } }
    expect(await codeOf(await send("PUT", `spaces/team/files/${hashOf("a")}`, said))).toEqual([413, "too_large"])
  })

  it("isn't there if the home doesn't offer it", async () => {
    start({ offers: { push: false, public: false } })
    expect(await codeOf(await send("PUT", `spaces/team/files/${hashOf("a")}`, { body: "a" }))).toEqual([404, "not_found"])
    const described = await handler(new Request("https://memory.example/.well-known/common-artifacts"))
    expect((await bodyOf(described)).features).toEqual([])
  })
})

describe("who asks", () => {
  it("is an agent unless the request says something else", async () => {
    const { id } = await create()
    parts.host.store.share(id, "u-kim", all, [])
    expect((await send("GET", `artifacts/${id}`, { token: "kim" })).status).toBe(200)
    for (const path of [`artifacts/${id}`, `artifacts/${id}/versions`]) {
      const answer = await handler(new Request(`${parts.host.api}/${path}`, { headers: { authorization: "Bearer kim" } }))
      expect(await codeOf(answer)).toEqual([404, "not_found"])
    }
  })

  it("is named by the token, and an agent only claims its name", async () => {
    const agent = { "common-artifacts-for": "agent", "common-artifacts-agent": "R%C3%A9port\u0020%E2%80%AEx%00" }
    const { updatedBy } = await create("1", { headers: agent })
    expect(updatedBy).toMatchObject({ person: { name: "Ada" }, agent: { name: "R\u00e9port x", system: "Acme agents" } })
    expect(updatedBy.agent.id).toBeUndefined()
    const unnamed = await create("2", { headers: { "common-artifacts-for": "agent" } })
    expect(unnamed.updatedBy.agent.name).toBe("Acme agents")
  })

  it("is worked out from a request without its content, which stays for the SDK", async () => {
    const { authenticate } = parts.host
    parts.host.authenticate = async (request) => {
      expect(await request.text()).toBe("")
      return authenticate(request)
    }
    expect((await create()).id).toBeTypeOf("string")
  })

  it("never gets more than the token allows", async () => {
    const { id } = await create()
    const { access } = await bodyOf(await send("GET", `artifacts/${id}`, { token: "reader" }))
    expect(access).toEqual({ can: ["read"], agents: ["read"], visibleTo: "private" })
    const refused = await send("DELETE", `artifacts/${id}`, { token: "reader" })
    expect(refused.headers.get("www-authenticate")).toContain('error="insufficient_scope", scope="artifacts:write"')
    expect(await codeOf(refused)).toEqual([403, "not_allowed"])
    expect((await send("GET", `artifacts/${id}`)).status).toBe(200)
  })

  it("has to sign in, and hears how", async () => {
    start({ auth: { token: true, oauth: { resourceMetadata: "https://memory.example/meta" } } })
    for (const token of [null, "wrong"]) {
      const answer = await send("GET", "me", { token })
      expect(answer.headers.get("www-authenticate")).toMatch(/^Bearer (error="invalid_token", )?resource_metadata="https:\/\/memory.example\/meta"$/)
      expect(await codeOf(answer)).toEqual([401, "not_signed_in"])
    }
    expect(await bodyOf(await send("GET", "me"))).toEqual({ id: expect.stringMatching(/^p_[0-9a-f]{24}$/), name: "Ada" })
  })

  it("can be nobody, only for what is public, and never finds out about anything else", async () => {
    const { id, current } = await create()
    const paths = [`artifacts/${id}`, `artifacts/${id}/versions`, `artifacts/${id}/versions/${current}`, `artifacts/${id}/files/${hashOf("hello")}`]
    const statuses = async (token: string | null) => Promise.all(paths.map(async (path) => (await send("GET", path, { token })).status))
    expect(await statuses(null)).toEqual([401, 401, 401, 401])
    expect((await send("GET", "artifacts/none", { token: null })).status).toBe(401)
    parts.host.store.setPublic(id, true)
    expect(await statuses(null)).toEqual([200, 200, 200, 200])
    expect(await statuses("wrong")).toEqual([401, 401, 401, 401])
    const shown = await bodyOf(await send("GET", `artifacts/${id}`, { token: null }))
    expect([shown.me, shown.access]).toEqual([undefined, { can: ["read"], agents: ["read"], visibleTo: "public" }])
    for (const [method, path] of [["GET", "artifacts"], ["GET", "spaces"], ["GET", "nothing"], ["DELETE", `artifacts/${id}`]] as const) {
      expect((await send(method, path, { token: null })).status).toBe(401)
    }
    await send("DELETE", `artifacts/${id}`)
    expect(await codeOf(await send("GET", `artifacts/${id}`, { token: null }))).toEqual([401, "not_signed_in"])
    expect(await codeOf(await send("GET", `artifacts/${id}`))).toEqual([410, "gone"])
  })

  it("has to sign in for public artifacts too, if the home doesn't offer them", async () => {
    start({ offers: { push: true, public: false } })
    const { id } = await create()
    parts.host.store.setPublic(id, true)
    expect(await codeOf(await send("GET", `artifacts/${id}`, { token: null }))).toEqual([401, "not_signed_in"])
  })
})

describe("answers", () => {
  it("say what the home can do", async () => {
    const answer = await handler(new Request("https://memory.example/.well-known/common-artifacts"))
    expect(await bodyOf(answer)).toEqual({
      versions: [1], name: "Memory", api: "https://memory.example/common-artifacts/v1", features: ["push", "comments", "data", "public"],
      auth: ["token"], limits: { fileBytes: 50 << 20, versionBytes: 50 << 20, files: 500, manifestBytes: 1 << 20, recordBytes: 1 << 16, records: 10_000 },
    })
  })

  it("have comments only if the home offers them", async () => {
    const { id, current } = await create()
    const body = JSON.stringify({ version: current, text: "a" })
    const headers = { "idempotency-key": "1" }
    const added = await send("POST", `artifacts/${id}/comments`, { body, headers })
    const comment = await bodyOf(added)
    expect([added.status, JSON.stringify(comment).includes("u-ada")]).toEqual([201, false])
    expect(await codeOf(await send("POST", `artifacts/${id}/comments`, { body, headers, token: "reader" }))).toEqual([403, "not_allowed"])
    const change = JSON.stringify({ resolved: "yes" })
    expect(await codeOf(await send("PATCH", `artifacts/${id}/comments/${comment.id}`, { body: change }))).toEqual([400, "invalid"])
    expect(await codeOf(await send("DELETE", `artifacts/${id}/comments/${comment.id}`, { token: "reader" }))).toEqual([403, "not_allowed"])
    handler = createHandler({ ...parts.host, offers: { push: true, public: true } })
    expect(await codeOf(await send("GET", `artifacts/${id}/comments`))).toEqual([404, "not_found"])
  })

  it("have saved data without pictures, and only if the home offers it", async () => {
    const avatar = "https://pictures.example/1.png"
    start({ tokens: { ada: { ...tokens.ada, person: { ...adaHerself, avatar } }, reader: tokens.reader } })
    const artifacts = createArtifacts(parts.host)
    const { artifact } = await artifacts.publish(ada, { space: "team", ...page, data: { tasks: {} } })
    const [place, headers] = [`artifacts/${artifact.id}/data/tasks`, { "idempotency-key": "1", "if-match": '"1"' }]
    const body = JSON.stringify({ value: "u-ada" })
    const added = await send("POST", place, { body, headers })
    const record = await bodyOf(added)
    expect([added.status, record]).toEqual([201, {
      id: record.id, value: "u-ada", by: { person: { id: expect.stringMatching(/^p_/) as string, name: "Ada" } }, rev: 1,
      createdAt: "2027-01-04T09:30:00.000Z",
    }])
    expect((await send("PUT", `${place}/${record.id}`, { body, headers })).status).toBe(200)
    expect(await codeOf(await send("PUT", `${place}/${record.id}`, { body, headers: { "if-match": "*" } }))).toEqual([400, "invalid"])
    expect(await codeOf(await send("GET", `${place}/changes?after=0&wait=soon`))).toEqual([400, "invalid"])
    for (const [method, path] of [["POST", place], ["PUT", `${place}/${record.id}`], ["DELETE", `${place}/${record.id}`]] as const) {
      expect(await codeOf(await send(method, path, { body, headers, token: "reader" }))).toEqual([403, "not_allowed"])
    }
    handler = createHandler({ ...parts.host, offers: { push: true, public: true } })
    expect(await codeOf(await send("GET", place))).toEqual([404, "not_found"])
  })

  it("have a tag that changes with the access", async () => {
    const { id } = await create()
    const tagOf = async () => (await send("GET", `artifacts/${id}`)).headers.get("etag") ?? ""
    const tag = await tagOf()
    const again = await send("GET", `artifacts/${id}`, { headers: { "if-none-match": `"x", W/${tag}` } })
    expect([again.status, await again.text()]).toEqual([304, ""])
    parts.host.store.share(id, "u-kim", ["read"])
    expect(await tagOf()).not.toBe(tag)
  })

  it("send a file in parts, and never as a page of the home", async () => {
    const { id } = await create()
    const path = `artifacts/${id}/files/${hashOf("hello")}`
    const whole = await send("GET", path)
    expect(Object.fromEntries(whole.headers)).toMatchObject({
      "content-type": "application/octet-stream", "content-disposition": "attachment", "x-content-type-options": "nosniff",
      "content-length": "5", "accept-ranges": "bytes",
    })
    expect(await whole.text()).toBe("hello")
    const etag = whole.headers.get("etag") ?? ""
    const part = async (headers: Record<string, string>) => {
      const answer = await send("GET", path, { headers })
      return [answer.status, answer.headers.get("content-range"), await answer.text()]
    }
    expect(await part({ range: "bytes=1-2" })).toEqual([206, "bytes 1-2/5", "el"])
    expect(await part({ range: "bytes=1-2", "if-range": etag })).toEqual([206, "bytes 1-2/5", "el"])
    expect(await part({ range: "bytes=1-2", "if-range": '"old"' })).toEqual([200, null, "hello"])
    expect(await part({ range: "bytes=9-" })).toEqual([416, "bytes */5", expect.stringContaining('"code":"invalid_range"')])
    const head = await send("HEAD", path)
    expect([head.status, head.headers.get("content-length"), await head.text()]).toEqual([200, "5", ""])
  })

  it("have pages", async () => {
    for (let index = 0; index < 51; index++) await create(`${index}`)
    const first = await bodyOf(await send("GET", "artifacts?space=team"))
    const second = await bodyOf(await send("GET", `artifacts?space=team&cursor=${encodeURIComponent(first.next)}`))
    expect([first.items.length, second.items.length, "next" in second]).toEqual([50, 1, false])
    expect(await codeOf(await send("GET", "artifacts?cursor=x"))).toEqual([400, "invalid"])
    expect(await bodyOf(await send("GET", "spaces", { token: "kim" }))).toEqual({ items: [{ id: "team", name: "Team", canPush: true }] })
  })

  it("know every address of the API, and no other", async () => {
    for (const path of ["", "artifacts/", "artifacts/a/b", "artifacts/%", "me/x", "../v1x/me"]) {
      expect((await send("GET", path)).status, path).toBe(404)
    }
    expect((await handler(new Request("https://memory.example/common-artifacts/v11/me"))).status).toBe(404)
    expect((await send("PATCH", "me")).status).toBe(404)
    start({ api: "/v1/" })
    const local = await handler(new Request("http://localhost/v1/me", { headers: { authorization: "Bearer ada" } }))
    expect(local.status).toBe(200)
  })

  it("say when to try again, and tell the home about its own mistakes", async () => {
    parts.host.authenticate = async () => { throw new ArtifactError("rate_limited", "Slow down.", { retryAfterSeconds: 1.2 }) }
    const limited = await send("GET", "me")
    expect([limited.headers.get("retry-after"), ...await codeOf(limited)]).toEqual(["2", 429, "rate_limited"])
    expect(parts.errors).toEqual([])
    const mistake = new Error("password=hunter2")
    parts.host.authenticate = async () => { throw mistake }
    const failed = await send("GET", "me")
    expect(await failed.text()).not.toContain("hunter2")
    expect([failed.status, parts.errors]).toEqual([500, [mistake]])
    parts.host.onError = () => { throw new Error("logger") }
    expect((await send("GET", "me")).status).toBe(500)
  })
})

it("needs a secret for the IDs that is long enough", async () => {
  expect(() => createHandler({ ...parts.host, idSecret: "short" })).toThrow("idSecret")
  expect(await refusal(createArtifacts(parts.host).publish(ada, { space: "team", ...page }))).toBe("nothing was refused")
})
