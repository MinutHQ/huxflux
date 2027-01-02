import { afterAll, describe, expect, it } from "vitest"

import { describeFile, makeManifest } from "../../format/index.ts"
import { memoryHost, serverTests } from "../../testing/index.ts"
import { createHandler } from "../index.ts"
import { adaHerself, all, kimHerself, spaces } from "../server.fixture.ts"
import { listen } from "./node.fixture.ts"

const system = { id: "acme", name: "Acme" }
const host = memoryHost({
  spaces,
  api: "/v1",
  tokens: { ada: { person: adaHerself, system, scopes: all }, kim: { person: kimHerself, system, scopes: all } },
})
const { server, address } = await listen(createHandler(host))
afterAll(() => void server.close())

it("works in a real server, with a large file that arrives in parts", async () => {
  const send = (method: string, path: string, body?: BodyInit) => fetch(`${address}/v1/${path}`, {
    method, headers: { authorization: "Bearer ada", "idempotency-key": "k" }, ...(body !== undefined && { body, duplex: "half" }),
  } as RequestInit)
  const content = new Uint8Array(5 << 20).map((_, index) => index % 251)
  const file = await describeFile("data.bin", content)
  const parts = () => new Blob([content]).stream()
  expect((await send("PUT", `spaces/team/files/${file.sha256}`, parts())).status).toBe(204)
  expect((await send("PUT", `spaces/team/files/${"0".repeat(64)}`, parts())).status).toBe(400)
  expect(host.files.count).toBe(1)

  const { bytes } = makeManifest({ title: "Data", text: "Data.", files: [file] })
  const manifest = new TextDecoder().decode(bytes)
  const made = await send("POST", "artifacts", JSON.stringify({ space: "team", manifest }))
  const { id } = await made.json() as { id: string }
  const back = await send("GET", `artifacts/${id}/files/${file.sha256}`)
  expect(Buffer.from(await back.arrayBuffer()).equals(content)).toBe(true)
  expect((await send("HEAD", `artifacts/${id}/files/${file.sha256}`)).headers.get("content-length")).toBe(String(5 << 20))
})

describe("a real server", async () => {
  const people = { person: { token: "ada", space: "team" }, someoneElse: { token: "kim", space: "team" } }
  const share = async (id: string, access: { can: typeof all; agents: typeof all }) =>
    host.store.share(id, kimHerself.id, access.can, access.agents)
  for (const { name, skip, run } of await serverTests({ address, ...people, share })) it.skipIf(skip !== undefined)(name, run)
})
