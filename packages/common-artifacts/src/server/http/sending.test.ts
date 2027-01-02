import { beforeEach, expect, it } from "vitest"

import { hashContent } from "../../format/index.ts"
import { memoryHost } from "../../testing/index.ts"
import { createArtifacts, createHandler, type Action, type Caller } from "../index.ts"
import { ada, adaHerself, all, page, refusal } from "../server.fixture.ts"

const system = { id: "acme", name: "Acme" }
const people = ["ed", "rea", "nobody", "guest"].map((id) => ({ id, name: id }))
const spaces = [
  { id: "private", name: "Private", fileScope: "s", members: [adaHerself.id] },
  { id: "team", name: "Team", fileScope: "s", members: [adaHerself.id, "guest"] },
]

const text = "from outside"
const { sha256 } = await hashContent(text)
let host: ReturnType<typeof memoryHost>
let artifact: { id: string; current: string }

beforeEach(async () => {
  const signIn = (person: { id: string; name: string }) => [person.id, { person, system, scopes: all }] as const
  host = memoryHost({ spaces, tokens: Object.fromEntries(people.map(signIn)) })
  artifact = (await createArtifacts(host).publish(ada, { space: "private", ...page })).artifact
  const share = (person: string, can: Action[], agents: Action[]) => host.store.share(artifact.id, person, can, agents)
  share("ed", all, ["read"])
  share("rea", ["read", "use", "comment"], ["read"])
})

/** Asks which files are missing, sends one, and returns the two answers. */
async function sendTo(place: string, token: string, actingAs = "person") {
  const handler = createHandler(host)
  const send = async (method: string, path: string, body: string) => {
    const headers = { authorization: `Bearer ${token}`, "common-artifacts-for": actingAs }
    const answer = await handler(new Request(`${host.api}/${place}/${path}`, { method, headers, body }))
    const said = answer.status === 204 ? {} : await answer.json() as { code?: string; sha256?: string[] }
    return said.code ?? said.sha256 ?? answer.status
  }
  return [await send("POST", "missing", JSON.stringify({ sha256: [sha256] })), await send("PUT", `files/${sha256}`, text)]
}

it("sends files for one artifact to those who may change it, even if they can't see its space", async () => {
  const place = `artifacts/${artifact.id}`
  expect(await sendTo("spaces/private", "ed")).toEqual(["not_found", "not_found"])
  expect(await sendTo(place, "rea")).toEqual(["not_allowed", "not_allowed"])
  expect(await sendTo(place, "ed", "agent")).toEqual(["not_allowed", "not_allowed"])
  expect(await sendTo(place, "nobody")).toEqual(["not_found", "not_found"])
  expect(await sendTo("artifacts/none", "ed")).toEqual(["not_found", "not_found"])
  expect(host.files.count).toBe(1)

  expect(await sendTo(place, "ed")).toEqual([[sha256], 204])
  expect(await sendTo(place, "ed")).toEqual([[], 204])
  expect(host.files.count).toBe(2)

  const manifest = JSON.stringify({
    format: 1, kind: "file", title: "2", text: "2", entry: "a",
    files: [{ path: "a", type: "text/plain", size: text.length, sha256 }],
  })
  const answer = await createHandler(host)(new Request(`${host.api}/${place}/versions`, {
    method: "POST",
    headers: { authorization: "Bearer ed", "common-artifacts-for": "person" },
    body: JSON.stringify({ basedOn: artifact.current, manifest }),
  }))
  expect(answer.status).toBe(201)
})

it("does the same in code", async () => {
  const artifacts = createArtifacts(host)
  const editor: Caller = { person: { id: "ed", name: "ed" }, actingAs: "person" }
  const theirAgent: Caller = { ...editor, actingAs: "agent", agent: { name: "Helper" }, system }
  const to = { artifact: artifact.id }
  expect(await artifacts.missing(editor, to, [sha256])).toEqual([sha256])
  await artifacts.upload(editor, to, { sha256 }, new Blob([text]).stream())
  expect(await artifacts.missing(editor, to, [sha256])).toEqual([])
  expect(await refusal(artifacts.missing(theirAgent, to, []))).toBe("not_allowed")
})

it("only takes files for a space from those who can create artifacts in it", async () => {
  expect(await sendTo("spaces/team", "guest")).toEqual([[sha256], 204])
  const { store } = host
  const get = store.getSpace.bind(store)
  store.getSpace = async (caller, id) => {
    const space = await get(caller, id)
    return space && { ...space, canPush: false }
  }
  expect(await sendTo("spaces/team", "guest")).toEqual(["not_allowed", "not_allowed"])
})
