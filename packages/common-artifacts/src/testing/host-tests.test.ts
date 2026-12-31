import { describe, expect, it } from "vitest"

import type { Caller } from "../server/index.ts"
import { hostTests, MemoryFiles, type HostTest, type HostUnderTest } from "./index.ts"
import { waitingStore, type StoreFunction } from "./waiting-store.fixture.ts"

const spaces = [{ id: "team", name: "Team", fileScope: "acme", members: ["ada", "kim"] }]
const ada: Caller = { person: { id: "ada", name: "Ada" }, actingAs: "person" }
const kim: Caller = { person: { id: "kim", name: "Kim" }, actingAs: "person" }

const opening = (unlocked: StoreFunction[]) => async (): Promise<HostUnderTest> => {
  const { store, app } = waitingStore(spaces, unlocked)
  const share: HostUnderTest["share"] = async (id, { person }, can) => app.share(id, person.id, can)
  return { store, files: new MemoryFiles(), comments: store, data: store, space: "team", people: [ada, kim], share }
}

describe("a store with locks", () => {
  for (const { name, run } of hostTests(opening([]), { comments: true, data: true })) it(name, run, 60_000)
})

describe("a store without locks", () => {
  const all: StoreFunction[] = [
    "createArtifact", "addVersion", "finishUpload", "markUnusedFiles", "deleteVersion", "deleteArtifact", "keepFiles", "addComment",
    "addRecord", "changeRecord",
  ]
  const race = (start: string): HostTest => {
    const found = hostTests(opening(all), { comments: true, data: true }).find(({ name }) => name.startsWith(start))
    if (!found) throw new Error(`There is no test "${start}"`)
    return found
  }

  it.each(["20 editors", "20 requests", "20 uploads", "pushes against", "deleting against", "20 workers", "20 comments", "20 votes", "20 records with", "20 changes", "20 records at"])(
    "fails: %s",
    async (start) => {
      await expect(race(start).run()).rejects.toThrow()
    },
    60_000,
  )

  it("fails if only cleaning up forgot them", async () => {
    const tests = hostTests(opening(["markUnusedFiles"]))
    const cleaning = tests.find(({ name }) => name.startsWith("pushes against"))
    await expect(cleaning?.run()).rejects.toThrow("either used or marked")
  })
})

it("skips the races for a database that does one transaction at a time", () => {
  const skipped = hostTests(opening([]), { oneAtATime: true }).filter(({ skip }) => skip !== undefined)
  expect(skipped.map(({ name }) => name).join()).toMatch(/^20 editors.*cleaning up.*20 workers/)
  expect(skipped).toHaveLength(6)
})
