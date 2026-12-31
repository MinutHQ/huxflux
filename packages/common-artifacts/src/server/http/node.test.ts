import { createServer, type IncomingMessage, type ServerResponse } from "node:http"
import type { AddressInfo } from "node:net"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"
import { afterAll, beforeAll, expect, it } from "vitest"

import { describeFile, makeManifest } from "../../format/index.ts"
import { memoryHost } from "../../testing/index.ts"
import { createHandler } from "../index.ts"
import { adaHerself, all, spaces } from "../server.fixture.ts"

const host = memoryHost({
  spaces, api: "/v1", tokens: { ada: { person: adaHerself, system: { id: "acme", name: "Acme" }, scopes: all } },
})
const handler = createHandler(host)

// The same as in the README.
async function answer(from: IncomingMessage, to: ServerResponse): Promise<void> {
  const { method = "GET", headers } = from
  const hasBody = method !== "GET" && method !== "HEAD"
  const request = new Request(`http://localhost${from.url}`, {
    method,
    headers: headers as Record<string, string>,
    ...(hasBody && { body: Readable.toWeb(from) as ReadableStream, duplex: "half" }),
  })
  const response = await handler(request)
  to.writeHead(response.status, Object.fromEntries(response.headers))
  if (response.body) await pipeline(Readable.fromWeb(response.body as Parameters<typeof Readable.fromWeb>[0]), to)
  else to.end()
}

const server = createServer((from, to) => void answer(from, to).catch(() => to.destroy()))
let address = ""
beforeAll(async () => {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
  address = `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`
})
afterAll(() => void server.close())

it("works in a real server, with a large file that arrives in parts", async () => {
  const send = (method: string, path: string, body?: BodyInit) => fetch(`${address}/${path}`, {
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
