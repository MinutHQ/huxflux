import { createHash } from "node:crypto"
import { expect, it } from "vitest"

import { hashContent } from "../../format/index.ts"
import { memoryHost } from "../../testing/index.ts"
import { ArtifactError, createArtifacts, createHandler, type Caller } from "../index.ts"
import { all } from "../server.fixture.ts"
import { idHere, Others, withoutEmails } from "./others.ts"

it("makes the same IDs as the library for Rust", () => {
  const expected = createHash("sha256").update("7:s\u00e9cret5:art_13:kim").digest("hex").slice(0, 24)
  expect(idHere("s\u00e9cret", "art_1", "kim")).toBe(expected)
  const others = [idHere("s\u00e9cret", "art_2", "kim"), idHere("other", "art_1", "kim"), idHere("s\u00e9cret", "art_1k", "im")]
  expect(others).not.toContain(expected)
})

it("takes addresses for mail out of names", () => {
  expect(withoutEmails("Ada <ada.l@mail.example>, kim@x")).toBe("Ada <ada.l>, kim")
  expect(withoutEmails("Ada @ home")).toBe("Ada @ home")
})

// Everything that must stay inside, apart from addresses for mail. Each is somewhere where the home gives it to the SDK.
const INSIDE = ["ada-77@", "kim-88", "helper-99", "secret-context", "scope-55", "system-66"]
const ada = { id: "ada-77@mail.example", name: "ada-77@mail.example", avatar: "https://a.example/ada-77%40mail.example.png" }
const kim = { id: "kim-88", name: "kim-88", avatar: "https://a.example/u/kim-88/1.png" }
const context = { conversation: "secret-context", mail: "context@mail.example" }

function home() {
  const system = { id: "system-66", name: "Acme of boss@mail.example" }
  const signIn = (person: typeof ada) => ({ person, system, scopes: all, context })
  const host = memoryHost({
    spaces: [{ id: "team", name: "Team of ada@mail.example", fileScope: "scope-55", members: [ada.id, kim.id] }],
    tokens: { ada: signIn(ada), kim: signIn(kim) },
  })
  const handler = createHandler(host)
  const answers: string[] = []
  const send = async (method: string, path: string, body?: BodyInit, token = "ada", as = "person") => {
    const headers = { authorization: `Bearer ${token}`, "common-artifacts-for": as, "idempotency-key": path + String(body) }
    const answer = await handler(new Request(`${host.api}/${path}`, { method, headers, ...(body && { body }) }))
    const text = await answer.text()
    answers.push(`${method} ${answer.status} ${JSON.stringify([...answer.headers])} ${text}`)
    return { status: answer.status, text }
  }
  return { host, send, answers }
}

function checkAll(answers: string[]): void {
  for (const answer of answers) {
    for (const inside of INSIDE) expect(answer).not.toContain(inside)
    expect(answer).not.toMatch(/@|%40/)
  }
}

it("keeps everything of the home inside, in every answer", async () => {
  const { host, send, answers } = home()
  const artifacts = createArtifacts(host)
  const own: Caller = { person: ada, actingAs: "agent", agent: { id: "helper-99", name: "Helper", avatar: "https://a.example/helper-99" }, context }
  const publication = { title: "1", text: "1", files: [{ path: "a", content: "a" }] }
  const { artifact } = await artifacts.publish(own, { space: "team", ...publication })
  const { id, current } = artifact
  host.store.share(id, kim.id, all, all)
  const { sha256, size } = await hashContent("a")
  const manifest = (title: string) =>
    JSON.stringify({ format: 1, kind: "file", title, text: "a", entry: "a", files: [{ path: "a", type: "a", size, sha256 }] })

  for (const as of ["person", "agent"]) {
    for (const path of ["me", "spaces", "artifacts", `artifacts/${id}`, `artifacts/${id}/versions`, "artifacts/none"]) {
      await send("GET", path, undefined, "kim", as)
    }
  }
  await send("GET", `artifacts/${id}/files/${sha256}`)
  await send("POST", "spaces/team/missing", JSON.stringify({ sha256: ["b".repeat(64)] }))
  await send("PUT", `spaces/team/files/${"b".repeat(64)}`, "a")
  expect((await send("POST", "artifacts", JSON.stringify({ space: "team", manifest: manifest("2") }))).status).toBe(201)
  const next = (basedOn: string, title: string) => JSON.stringify({ basedOn, manifest: manifest(title) })
  expect((await send("POST", `artifacts/${id}/versions`, next(current, "3"), "kim", "agent")).status).toBe(201)
  const late = await send("POST", `artifacts/${id}/versions`, next(current, "4"))
  expect(JSON.parse(late.text)).toMatchObject({
    code: "conflict", updatedBy: { person: { id: expect.stringMatching(/^p_/), name: "Someone" } },
  })
  await send("GET", `artifacts/${id}/versions`)
  await send("DELETE", `artifacts/${id}`, undefined, "kim")
  expect((await send("DELETE", `artifacts/${id}`)).status).toBe(204)
  await send("GET", `artifacts/${id}`)
  checkAll(answers)
  expect(answers.length).toBeGreaterThan(20)
})

it("keeps it inside in errors of the home as well", async () => {
  const { host, send, answers } = home()
  const by = { person: ada }
  const errors = [
    new Error(`${ada.id} ${context.conversation}`),
    new ArtifactError("conflict", "Ask ada@mail.example", { current: "x", updatedBy: by }),
  ]
  for (const error of errors) {
    host.store.getArtifact = async () => { throw error }
    host.store.listArtifacts = async () => { throw error }
    await send("GET", "artifacts/a")
    await send("GET", "artifacts")
  }
  checkAll(answers)
  expect(answers.map((answer) => answer.slice(0, 7))).toEqual(["GET 500", "GET 500", "GET 409", "GET 409"])
})

it("gives a person another ID in each artifact, and the same one within it", async () => {
  const { send } = home()
  const { sha256 } = await hashContent("a")
  await send("PUT", `spaces/team/files/${sha256}`, "a")
  const make = async (title: string) => {
    const files = [{ path: "a", type: "a", size: 1, sha256 }]
    const manifest = JSON.stringify({ format: 1, kind: "file", title, text: "a", entry: "a", files })
    const { text } = await send("POST", "artifacts", JSON.stringify({ space: "team", manifest }))
    return JSON.parse(text) as { me: string; owner: { id: string }; updatedBy: { person: { id: string } } }
  }
  const [one, two] = [await make("1"), await make("2")]
  const me = JSON.parse((await send("GET", "me")).text) as { id: string }
  expect(new Set([one.me, two.me, me.id]).size).toBe(3)
  expect([one.owner.id, one.updatedBy.person.id]).toEqual([one.me, one.me])
})

it("keeps a picture whose address says nothing about the person", () => {
  const others = new Others("s".repeat(32))
  const avatarOf = (id: string, avatar: string) => others.person("a", { id, name: "Ada", avatar }).avatar
  const fine = "https://a.example/v7/x71.png"
  expect(avatarOf("71", fine)).toBe(fine)
  for (const address of ["https://a.example/71.png", "https://a.example/%37%31", "http://a.example/x", "/x.png", "data:,x"]) {
    expect(avatarOf("71", address), address).toBeUndefined()
  }
})
