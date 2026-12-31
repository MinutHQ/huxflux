import { readFileSync } from "node:fs"
import { expect, it } from "vitest"

import { Net } from "../client/client.fixture.ts"
import { createClient } from "../client/index.ts"
import { describeFile, makeManifest } from "../format/index.ts"
import { STATUS } from "./http/answers.ts"
import { agentsAtFirst, type Action, type Author, type Caller } from "./index.ts"
import { mayKnow } from "./rights.ts"

const read = <Example>(name: string): Example =>
  JSON.parse(readFileSync(new URL(`../../../../crates/commonartifacts/examples/${name}.json`, import.meta.url), "utf8")) as Example

it("has the same codes and statuses as every other library", async () => {
  const { codes } = read<{ codes: Record<string, number> }>("errors")
  expect(STATUS).toEqual(codes)
  const home = {
    address: "https://a.example", api: "https://a.example/v1", name: "A", features: [], auth: [],
    limits: { fileBytes: 1, versionBytes: 1, files: 1, manifestBytes: 1 },
  }
  for (const [code, status] of Object.entries(codes)) {
    const fetch = async () => Response.json({ code }, { status })
    const client = createClient({ home, fetch, actingAs: "person", attempts: 1 })
    await expect(client.me(), code).rejects.toMatchObject({ code })
  }
})

it("gives agents the same at first as every other library", () => {
  const { examples } = read<{ examples: { can: Action[]; pushed: boolean; agents: Action[] }[] }>("agents")
  for (const { can, pushed, agents } of examples) expect(agentsAtFirst(can, pushed)).toEqual(agents)
})

it("tells the same people of a deletion as every other library", () => {
  interface Party { person: string; isAgent: boolean }
  const { cases } = read<{ cases: { about: string; asks: Party; involved: Party[]; answer: string }[] }>("deleted")
  const authorOf = ({ person, isAgent }: Party): Author =>
    ({ person: { id: person, name: "" }, ...(isAgent && { agent: { name: "" } }) })
  for (const { about, asks, involved, answer } of cases) {
    const [createdBy, deletedBy = createdBy] = involved.map(authorOf)
    if (!createdBy || !deletedBy) throw new Error("Someone must have made it")
    const person = { id: asks.person, name: "" }
    const caller: Caller = asks.isAgent ? { person, actingAs: "agent", agent: { name: "" } } : { person, actingAs: "person" }
    expect(mayKnow(caller, { createdBy, deletedBy }) ? "gone" : "not_found", about).toBe(answer)
  }
})

it("answers with the same statuses as every other library", async () => {
  const { answers } = read<{ answers: { request: string; status: number }[] }>("answers")
  const net = new Net()
  const { api } = await net.home()
  const client = await net.client()
  const content = "<p>1"
  const file = { ...await describeFile("index.html", content), type: "text/html" }
  const manifest = (title: string) =>
    new TextDecoder().decode(makeManifest({ title, text: "x", files: [file], data: { votes: {} } }).bytes)
  const seen = new Set<string>()
  const send = async (request: string, ids: string[], body?: unknown, headers: Record<string, string> = {}) => {
    const [method = "", path = ""] = request.split(" ")
    const left = [...ids]
    const address = api.replace(/\/$/, "") + path.replace(/\{\w+\}/g, () => encodeURIComponent(left.shift() ?? ""))
    const answer = await net.fetch(address, {
      method, redirect: "manual", credentials: "omit",
      headers: { authorization: "Bearer ada-token", "common-artifacts-for": "person", ...headers },
      ...(body !== undefined && { body: body === content ? content : JSON.stringify(body) }),
    })
    seen.add(`${request} ${answer.status}`)
  }
  const key = { "idempotency-key": "1" }
  const [space, hash] = ["team/1", file.sha256]
  const twice = async (...asked: Parameters<typeof send>) => (await send(...asked), await send(...asked))

  await send("POST /spaces/{space}/missing", [space], { sha256: [hash] })
  await send("PUT /spaces/{space}/files/{sha256}", [space, hash], content)
  await twice("POST /artifacts", [], { space, manifest: manifest("1") }, key)
  const [first] = (await client.list()).items
  if (!first) throw new Error("There must be an artifact")
  const { id, current } = first
  await send("POST /artifacts/{id}/missing", [id], { sha256: [hash] })
  await send("PUT /artifacts/{id}/files/{sha256}", [id, hash], content)
  await twice("POST /artifacts/{id}/versions", [id], { basedOn: current, manifest: manifest("2") })
  await twice("POST /artifacts/{id}/comments", [id], { version: current, text: "a" }, key)
  const [comment] = (await client.comments.list(id)).items
  await send("PATCH /artifacts/{id}/comments/{comment}", [id, comment?.id ?? ""], { text: "b" })
  await send("DELETE /artifacts/{id}/comments/{comment}", [id, comment?.id ?? ""])
  await twice("POST /artifacts/{id}/data/{collection}", [id, "votes"], { value: 1 }, key)
  const [record] = (await client.data.list({ artifactId: id, collection: "votes" })).items
  await send("PUT /artifacts/{id}/data/{collection}/{record}", [id, "votes", record?.id ?? ""], { value: 2 }, { "if-match": '"1"' })
  await send("DELETE /artifacts/{id}/data/{collection}/{record}", [id, "votes", record?.id ?? ""])
  await send("DELETE /artifacts/{id}/versions/{version}", [id, current])
  await send("DELETE /artifacts/{id}", [id])
  expect([...seen].sort()).toEqual(answers.map(({ request, status }) => `${request} ${status}`).sort())
})
