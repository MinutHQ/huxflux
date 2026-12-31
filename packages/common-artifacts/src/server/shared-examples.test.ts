import { readFileSync } from "node:fs"
import { expect, it } from "vitest"

import { createClient } from "../client/index.ts"
import { STATUS } from "./http/answers.ts"
import { agentsAtFirst, type Action } from "./index.ts"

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
