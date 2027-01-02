import { readFileSync } from "node:fs"
import { beforeEach, describe, expect, it } from "vitest"

import { createArtifacts, type Artifact, type Artifacts, type CommentRow } from "./index.ts"
import { ada, agentOf, kim, newHost, page, refusal } from "./server.fixture.ts"

let parts: ReturnType<typeof newHost>
let artifacts: Artifacts
let artifact: Artifact

beforeEach(async () => {
  parts = newHost()
  artifacts = createArtifacts(parts.host)
  artifact = (await artifacts.publish(ada, { space: "team", ...page })).artifact
})

const add = async (text = "a", who = ada): Promise<CommentRow> =>
  (await artifacts.addComment(who, artifact.id, { version: artifact.current, text })).comment
const change = (who: typeof ada, { id }: CommentRow, changes: { text?: string; resolved?: boolean }) =>
  refusal(artifacts.changeComment(who, artifact.id, id, changes))
const remove = (who: typeof ada, { id }: CommentRow) => refusal(artifacts.deleteComment(who, artifact.id, id))
const fine = "nothing was refused"

it("takes the same comments as every other library", async () => {
  const file = new URL("../../../../crates/commonartifacts/examples/comments.json", import.meta.url)
  type Example = Pick<CommentRow, "text" | "place">
  const { right, wrong } = JSON.parse(readFileSync(file, "utf8")) as { right: Example[]; wrong: Example[] }
  const { current: version, id } = artifact
  for (const example of right) {
    expect((await artifacts.addComment(ada, id, { version, ...example })).comment).toMatchObject(example)
  }
  for (const example of wrong) {
    expect(await refusal(artifacts.addComment(ada, id, { version, ...example })), JSON.stringify(example)).toBe("invalid")
  }
  expect((await artifacts.listComments(ada, id)).items).toHaveLength(right.length)
})

describe("a new comment", () => {
  it("has limits", async () => {
    expect((await add("\u{1f33b}".repeat(4000))).text).toHaveLength(8000)
    for (const text of ["a".repeat(4001), "a\0", "a\ud800", "\u001b[31m"]) expect(await refusal(add(text))).toBe("invalid")
  })

  it("keeps only what is known of a place", async () => {
    const place = { type: "quote", text: "a", more: 1 } as const
    const input = { version: artifact.current, text: "a", place }
    expect((await artifacts.addComment(ada, artifact.id, input)).comment.place).toEqual({ type: "quote", text: "a" })
    const area = { type: "area", x: 0.7, y: 0.1, width: 0.3, height: 0.9 } as const
    expect((await artifacts.addComment(ada, artifact.id, { ...input, place: area })).comment.place).toEqual(area)
  })

  it("is about a version of this artifact that is still there", async () => {
    const { artifact: next } = await artifacts.publish(ada, { artifact: artifact.id, basedOn: artifact.current, ...page, title: "2" })
    await artifacts.deleteVersion(ada, artifact.id, artifact.current)
    const on = (version: string) => refusal(artifacts.addComment(ada, artifact.id, { version, text: "a" }))
    expect(await on(artifact.current)).toBe("gone")
    expect(await on(next.current)).toBe(fine)
    for (const version of ["0".repeat(64), "", "x"]) expect(await on(version)).toBe("not_found")
  })

  it("with a key that was used before has to be the same in everything", async () => {
    const input = { version: artifact.current, text: "a", key: "1", place: { type: "quote", text: "b" } } as const
    const first = await artifacts.addComment(ada, artifact.id, input)
    expect(await artifacts.addComment(ada, artifact.id, input)).toEqual({ ...first, result: "repeated" })
    const other = { ...input, place: { type: "quote", text: "c" } } as const
    expect(await refusal(artifacts.addComment(ada, artifact.id, other))).toBe("invalid")
  })

  it("needs `comment`, which `write` doesn't include", async () => {
    parts.host.store.share(artifact.id, kim.person.id, ["read", "use", "write"])
    expect(await refusal(add("a", kim))).toBe("not_allowed")
    parts.host.store.share(artifact.id, kim.person.id, ["read", "comment"])
    expect((await add("a", agentOf(kim))).by).toMatchObject({ person: { id: kim.person.id }, agent: { name: "Helper" } })
  })
})

describe("changing and deleting", () => {
  it("is for whoever wrote it, and in part for those who may write", async () => {
    const mine = await add()
    expect(await change(kim, mine, { resolved: true })).toBe("not_found")
    parts.host.store.share(artifact.id, kim.person.id, ["read", "comment"])
    expect([await change(kim, mine, { text: "b" }), await change(kim, mine, { resolved: true }), await remove(kim, mine)])
      .toEqual(["not_allowed", "not_allowed", "not_allowed"])
    parts.host.store.share(artifact.id, kim.person.id, ["read", "write"])
    expect([await change(kim, mine, { text: "b", resolved: true }), await change(kim, mine, { resolved: true }), await remove(kim, mine)])
      .toEqual(["not_allowed", fine, fine])
  })

  it("counts what an agent wrote as the person's, but not the other way round", async () => {
    parts.host.store.share(artifact.id, kim.person.id, ["read", "comment"])
    const [byKim, byAgent] = [await add("a", kim), await add("b", agentOf(kim))]
    expect([await change(agentOf(kim), byKim, { text: "c" }), await remove(agentOf(kim), byKim)]).toEqual(["not_allowed", "not_allowed"])
    expect([await change(agentOf(kim), byAgent, { text: "c" }), await change(kim, byAgent, { text: "d" })]).toEqual([fine, fine])
    expect([await remove(kim, byAgent), await remove(kim, byAgent)]).toEqual([fine, "not_found"])
  })

  it("only marks a comment as edited if its text is another one", async () => {
    const { id } = await add()
    parts.clock.now = new Date("2027-01-05T00:00:00Z")
    expect((await artifacts.changeComment(ada, artifact.id, id, { text: "a", resolved: true })).editedAt).toBeUndefined()
    expect(await artifacts.changeComment(ada, artifact.id, id, { text: "b" })).toMatchObject({ editedAt: parts.clock.now, resolved: true })
    expect(await change(ada, { id } as CommentRow, {})).toBe("invalid")
  })
})

it("has no comments if the host has none", async () => {
  const { comments: _, ...host } = parts.host
  artifacts = createArtifacts(host)
  expect(await refusal(artifacts.listComments(ada, artifact.id))).toBe("not_found")
})
