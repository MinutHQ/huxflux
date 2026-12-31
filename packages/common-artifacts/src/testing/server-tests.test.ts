import { describe, expect, it } from "vitest"

import { createHandler, type Action } from "../server/index.ts"
import { memoryHost, serverTests, type ServerUnderTest } from "./index.ts"
import { waitingStore, type StoreFunction } from "./waiting-store.fixture.ts"

type Handler = (request: Request) => Promise<Response>
type Host = ReturnType<typeof memoryHost>

const scopes: Action[] = ["read", "use", "comment", "write"]
const signIn = (id: string) => ({ person: { id, name: id }, system: { id: "tests", name: "Tests" }, scopes })
const spaces = [{ id: "team/1", name: "Team", fileScope: "s", members: ["u-ada", "u-kim"] }]

function newHost(): Host {
  const auth = { token: true, oauth: { resourceMetadata: "https://memory.example/resource" } }
  return memoryHost({ spaces, tokens: { ada: signIn("u-ada"), kim: signIn("u-kim") }, auth })
}

function serverOf(host: Host, handler: Handler): ServerUnderTest {
  return {
    address: "https://memory.example",
    person: { token: "ada", space: "team/1" },
    someoneElse: { token: "kim", space: "team/1" },
    share: async (id, { can, agents }) => host.store.share(id, "u-kim", can, agents),
    makePublic: async (id) => host.store.setPublic(id, true),
    fetch: async (request) =>
      request.url.endsWith("/resource") ? Response.json({ authorization_servers: ["https://memory.example"] }) : handler(request),
  }
}

describe("this library's own server", async () => {
  const host = newHost()
  const tests = await serverTests(serverOf(host, createHandler(host)))
  for (const { name, skip, run } of tests) it.skipIf(skip !== undefined)(name, run)
  it("has nothing left of the tests", async () => {
    const { items } = await host.store.listArtifacts({ person: { id: "u-ada", name: "" }, actingAs: "person" }, { limit: 9 })
    expect(items).toEqual([])
  })
})

/** Changes the answers of a server that is right. */
const answering = (change: (answer: Response, request: Request) => Response | Promise<Response>) =>
  (right: Handler): Handler => async (request) => change(await right(request), request)

/** Changes the requests before they arrive. */
const asking = (change: (request: Request) => Request) => (right: Handler): Handler => (request) => right(change(request))

const withHeader = (request: Request, name: string, value: string | null) => {
  const headers = new Headers(request.headers)
  if (value === null) headers.delete(name)
  else headers.set(name, value)
  return new Request(request, { headers })
}

const withJson = (change: (body: Record<string, unknown>) => unknown) => answering(async (answer) => {
  if (!answer.headers.get("content-type")?.includes("json")) return answer
  const text = await answer.text()
  const { status, headers } = answer
  return new Response(JSON.stringify(change(JSON.parse(text) as Record<string, unknown>)), { status, headers })
})

const without = (name: string) => answering((answer) => {
  answer.headers.delete(name)
  return answer
})

const broken: Record<string, [test: string, server: (right: Handler, host: Host) => Handler]> = {
  "that writes the manifest again": ["a version comes back with its exact bytes", withJson((body) => body)],
  "that sends pages as its own": ["files are safe to open in a browser", without("content-disposition")],
  "without ETags": ["an ETag saves sending it again", without("etag")],
  "that says 404 without a type": ["an address or a method", answering((answer) =>
    answer.status === 404 ? new Response("Not found", { status: 404 }) : answer)],
  "that treats requests as a person's": ["agents start with nothing", asking((request) =>
    request.headers.has("common-artifacts-for") ? request : withHeader(request, "common-artifacts-for", "person"))],
  "that forgets keys": ["a key creates one artifact", asking((request) =>
    request.headers.has("idempotency-key") ? withHeader(request, "idempotency-key", crypto.randomUUID()) : request)],
  "that hides the agent": ["both the agent and its person", withJson((body) =>
    ({ ...body, ...("updatedBy" in body && { updatedBy: { person: (body.updatedBy as { person: unknown }).person } }) }))],
  "with one ID for a person": ["nobody can be followed", withJson((body) => ("me" in body ? { ...body, me: "ada" } : body))],
  "that says what is only hidden": ["what someone can't see", (right, host) => async (request) => {
    const answer = await right(request)
    const id = new URL(request.url).pathname.split("/")[4] ?? ""
    const isThere = await host.store.getArtifact({ person: { id: "u-ada", name: "" }, actingAs: "person" }, id)
    return answer.status === 404 && isThere ? Response.json({ code: "not_allowed" }, { status: 403 }) : answer
  }],
  "that tells which files others have": ["nobody finds out which files", (right, host) => {
    const { store } = host
    const keep = store.keepFiles.bind(store)
    store.keepFiles = async (files) => [
      ...await keep(files),
      ...await keep({ ...files, caller: { person: { id: "u-ada", name: "" }, actingAs: "person" } }),
    ]
    return right
  }],
  "that overwrites": ["nothing is overwritten", (right, host) => {
    const { store } = host
    const add = store.addVersion.bind(store)
    store.addVersion = async (caller, addition) => {
      const found = await store.getArtifact(caller, addition.artifactId)
      return add(caller, { ...addition, ...(found?.result === "found" && { basedOn: found.artifact.current }) })
    }
    return right
  }],
  "that takes a new artifact away from the agent": ["agents can go on", withJson((body) =>
    ("access" in body ? { ...body, access: { ...body.access as object, agents: [] } } : body))],
  "that tells agents what their person sent": ["agents don't hear", asking((request) =>
    request.url.endsWith("/missing") ? withHeader(request, "common-artifacts-for", "person") : request)],
  "that tells anyone which addresses exist": ["without a token", answering((answer, request) =>
    answer.status === 401 && request.url.includes("%ff") ? Response.json({ code: "not_found" }, { status: 404 }) : answer)],
  "with an error as plain text": ["errors always have", answering((answer, request) =>
    request.url.includes("%ff") ? new Response("Invalid URL", { status: 400 }) : answer)],
  "that lists nothing for an unknown space": ["a space that isn't there", answering((answer, request) =>
    request.url.includes("?space=") ? Response.json({ items: [] }) : answer)],
  "that says 404 for a wrong hash": ["a version comes back", answering((answer, request) =>
    request.url.endsWith("/files/x") ? Response.json({ code: "not_found" }, { status: 404 }) : answer)],
  "that says nothing about a wrong range": ["a part of a file", answering((answer) =>
    answer.status === 416 ? new Response(null, { status: 416, headers: answer.headers }) : answer)],
  "that ignores keys of comments": ["a key adds one comment", asking((request) =>
    request.url.endsWith("/comments") && request.method === "POST"
      ? withHeader(request, "idempotency-key", crypto.randomUUID()) : request)],
  "that lets agents edit what their person wrote": ["an agent can't change", asking((request) =>
    request.method === "PATCH" ? withHeader(request, "common-artifacts-for", "person") : request)],
  "that lets anyone edit a comment": ["comments of others", asking((request) =>
    request.method === "PATCH" ? withHeader(request, "authorization", "Bearer ada") : request)],
  "that never says that a text was edited": ["a comment is listed", withJson(({ editedAt: _, ...body }) => body)],
  "that takes any place": ["wrong comments", answering((answer, request) =>
    answer.status === 400 && request.url.endsWith("/comments") ? Response.json({}, { status: 201 }) : answer)],
  "that ignores rev": ["20 changes of one record", (right, host) => {
    const { store } = host
    const change = store.changeRecord.bind(store)
    store.changeRecord = async (caller, input) => {
      for (let rev = 1; ; rev++) {
        const changed = await change(caller, { ...input, rev })
        if (changed.result !== "conflict") return changed
      }
    }
    return right
  }],
  "that counts every vote": ["20 votes", (right, host) => {
    const { store } = host
    const add = store.addRecord.bind(store)
    store.addRecord = (caller, input) => add(caller, { ...input, onePerPerson: false })
    return right
  }],
  "that shows agents what people entered": ["a page only gets", asking((request) =>
    request.method === "GET" ? withHeader(request, "common-artifacts-for", "person") : request)],
  "that opens old records": ["a new version can't show", (right, host) => {
    const { store } = host
    const add = store.addRecord.bind(store)
    store.addRecord = (caller, input) => add(caller, { ...input, record: { ...input.record, isPrivate: false } })
    return right
  }],
  "that never says what was removed": ["a record is listed", withJson((body) => ("removed" in body ? { ...body, removed: [] } : body))],
  "without a start for changes": ["waiting for changes", withJson(({ after: _, ...body }) => body)],
  "that shows comments to anyone": ["without signing in, there", asking((request) =>
    request.headers.has("authorization") ? request : withHeader(request, "authorization", "Bearer ada"))],
  "that shows private artifacts to anyone": ["without signing in, only what is public", asking((request) =>
    request.headers.has("authorization") ? request : withHeader(request, "authorization", "Bearer ada"))],
}

describe("the tests find a server", () => {
  for (const [what, [name, change]] of Object.entries(broken)) {
    it(what, async () => {
      const host = newHost()
      const tests = await serverTests(serverOf(host, change(createHandler(host), host)))
      const test = tests.find((one) => one.name.startsWith(name))
      await expect(test?.run()).rejects.toThrow()
    })
  }

  const unlocked: StoreFunction[] = ["createArtifact", "addVersion", "finishUpload", "deleteVersion", "keepFiles"]
  it.each(["20 editors", "20 requests", "publishing a file again"])("without locks: %s", async (name) => {
    const host = { ...newHost(), store: waitingStore(spaces, unlocked).store }
    const tests = await serverTests({ ...serverOf(newHost(), createHandler(host)) })
    await expect(tests.find((one) => one.name.startsWith(name))?.run()).rejects.toThrow()
  })
})
