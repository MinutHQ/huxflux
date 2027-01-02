import { afterAll, expect, it } from "vitest"

import { createHandler } from "../server/index.ts"
import { adaHerself, all, page, spaces } from "../server/server.fixture.ts"
import { memoryHost } from "../testing/index.ts"
import { listen } from "../server/http/node.fixture.ts"
import { textOf, why } from "./client.fixture.ts"
import { createClient, discover } from "./index.ts"

const heard: string[] = []
const other = await listen(async ({ url, headers }) => {
  heard.push(`${url} ${headers.get("authorization")}`)
  return new Response("<p>1")
})
let redirectTo: string | null = null
const system = { id: "acme", name: "Acme" }
const host = memoryHost({ spaces, api: "/v1", tokens: { secret: { person: adaHerself, system, scopes: all } } })
const handler = createHandler(host)
const home = await listen(async (request) =>
  redirectTo === null ? handler(request) : new Response(null, { status: 307, headers: { location: redirectTo } }))
afterAll(() => {
  home.server.close()
  other.server.close()
})

it("works with a real network, and keeps the token away from other servers", async () => {
  const client = createClient({ home: await discover(home.address, { fetch }), fetch, token: "secret", actingAs: "person", attempts: 1 })
  const { artifact } = await client.publish({ space: "team", ...page })
  const { manifest } = await client.readVersion(artifact.id, artifact.current)
  const [file] = manifest.files
  if (!file) throw new Error("There must be a file")
  expect(await textOf(await client.openFile(artifact.id, file))).toBe("<p>1")

  redirectTo = `${other.address}/elsewhere`
  expect(await why(client.me())).toBe("redirected")
  expect(await why(client.publish({ space: "team", ...page }))).toBe("redirected")
  expect(heard).toEqual([])
  expect(await textOf(await client.openFile(artifact.id, file))).toBe("<p>1")
  expect(heard).toEqual(["http://localhost/elsewhere null"])

  home.server.close()
  home.server.closeAllConnections()
  expect(await why(client.me())).toBe("unreachable")
})
