import { beforeEach, expect, it } from "vitest"

import type { Caller } from "../server/index.ts"
import { Kit } from "./host-kit.ts"
import { MemoryFiles, MemoryStore } from "./index.ts"

// What every host has to do is in the tests for hosts. This is what the store in memory decides itself.
const ada: Caller = { person: { id: "ada", name: "Ada" }, actingAs: "person" }
const kim: Caller = { person: { id: "kim", name: "Kim" }, actingAs: "person" }
const acme = { id: "acme", name: "Acme agents" }
const agentOf = ({ person }: Caller, system = acme): Caller =>
  ({ person, actingAs: "agent", agent: { name: "Report agent", system: system.name }, system })

let store: MemoryStore
let kit: Kit<unknown>

beforeEach(async () => {
  store = new MemoryStore([{ id: "team", name: "Team", fileScope: "acme", members: ["ada", "kim"] }])
  const share = async (id: string, { person }: Caller, can: Parameters<MemoryStore["share"]>[2]) =>
    store.share(id, person.id, can)
  kit = await Kit.of({ store, files: new MemoryFiles(), space: "team", people: [ada, kim], share })
})

it("checks access again in the same step as each change", async () => {
  const { id } = await kit.create("v1")
  await kit.add(id, "v1", "v2")
  const changes = (caller: Caller) => Promise.all([
    kit.add(id, "v2", "v3", [], caller),
    kit.deleteVersion(id, "v1", caller),
    kit.deleteArtifact(id, caller),
  ])
  const refused = (result: string) => [{ result }, { result }, { result }]
  expect(await changes(kim)).toEqual(refused("not_found"))
  store.share(id, "kim", ["read", "use", "comment"], ["read"])
  expect(await changes(kim)).toEqual(refused("not_allowed"))
  store.share(id, "kim", ["read", "write"], ["read"])
  expect(await changes(agentOf(kim))).toEqual(refused("not_allowed"))
  expect((await changes(kim)).map(({ result }) => result)).toEqual(["added", "not_allowed", "not_allowed"])
})

it("is closed to agents of other systems, except of the one that pushed it", async () => {
  const { id } = await kit.create("v1", [], agentOf(ada))
  const list = async (caller: Caller) =>
    (await store.listArtifacts(caller, { limit: 9 })).items.map(({ artifact }) => artifact.id)
  expect(await list(agentOf(ada))).toEqual([id])
  expect(await list(agentOf(ada, { id: "other", name: "Other" }))).toEqual([])
  expect(await list(ada)).toEqual([id])
  store.share(id, ada.person.id, [], [])
  expect(await list(agentOf(ada))).toEqual([])
  expect(await list(ada)).toEqual([id])
  expect(await list(kim)).toEqual([])
  expect(await store.getArtifact(null, id)).toBeNull()
  store.setPublic(id, true)
  expect(await store.getArtifact(null, id)).toMatchObject({ access: { can: ["read"], visibleTo: "public" } })
})
