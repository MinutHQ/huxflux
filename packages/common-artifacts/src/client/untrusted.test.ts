import { beforeEach, describe, expect, it } from "vitest"

import { sha256 } from "../format/index.ts"
import { HOME, json, Net, page, textOf, why } from "./client.fixture.ts"
import { createClient, discover, type Client } from "./index.ts"

let net: Net
let client: Client

beforeEach(async () => {
  net = new Net()
  client = await net.client()
})

const hashOf = (text: string) => sha256(new TextEncoder().encode(text))
const row = (change = {}) => ({
  id: "a", title: "A", kind: "file", current: hashOf("a"), updatedAt: "2027-01-04T09:30:00Z",
  access: { can: ["read"], agents: [], visibleTo: "private" }, ...change,
})
const attempts = (one: Client): Record<string, () => Promise<unknown>> => ({
  me: () => one.me(),
  list: () => one.list(),
  get: () => one.get("a"),
  readVersion: () => one.readVersion("a", hashOf("a")),
  publish: () => one.publish({ space: "team/1", ...page("1") }),
  delete: () => one.deleteArtifact("a"),
})

describe("the token", () => {
  it("never follows a redirect", async () => {
    for (const status of [301, 302, 303, 307, 308]) {
      net.instead = () => new Response(null, { status, headers: { location: "https://evil.example/" } })
      for (const [name, attempt] of Object.entries(attempts(client))) {
        expect(await why(attempt()), `${name} ${status}`).toBe("redirected")
      }
      expect(await why(discover("memory.example", net))).toBe("redirected")
    }
    expect(net.seen.every(({ url }) => url.startsWith(HOME))).toBe(true)
  })

  it("only goes to the address that the person has entered, also if the description was changed later", async () => {
    const home = await net.home()
    for (const api of ["https://evil.example/v1", "http://memory.example/v1", "//evil.example/", "https://memory.example:444/"]) {
      expect(() => createClient({ home: { ...home, api }, fetch: net.fetch, actingAs: "person" }), api).toThrow()
      net.instead = () => json({ versions: [1], name: "A", api })
      expect(await why(discover("memory.example", net)), api).toBe("bad_address")
    }
  })

  it("stays out of the storage, which is asked once", async () => {
    const [content, address] = ["hello", "https://files.example/a?key=1"]
    const file = { sha256: hashOf(content), size: 5 }
    const hop = (to: string) => new Response(null, { status: 307, headers: { location: to } })
    net.instead = ({ url }) => (url === address ? new Response(content) : hop(address))
    expect(await textOf(await client.openFile("a", file))).toBe("hello")
    expect(net.seen.at(-1)).toMatchObject({ url: address, token: null })
    expect(net.seen.at(-1)?.headers.has("common-artifacts-for")).toBe(false)
    net.instead = ({ url }) => hop(url === address ? "https://files.example/b" : address)
    expect(await why(client.openFile("a", file))).toBe("wrong_answer")
    expect(net.seen.some(({ url }) => url === "https://files.example/b")).toBe(false)
    for (const inside of ["http://files.example/", "https://10.0.0.1/", "http://localhost:1/", "https://169.254.169.254/", "file:///etc/passwd"]) {
      net.instead = () => hop(inside)
      expect(await why(client.openFile("a", file)), inside).toBe("bad_address")
    }
  })

  it("isn't in an error if it has a wrong letter", async () => {
    const wrong = await net.client({ token: "ada\ntoken" })
    const error = await wrong.me().catch((thrown: unknown) => thrown)
    expect(String(error)).toContain("isn't a token")
    expect(String(error)).not.toContain("ada")
  })
})

describe("what a server sends", () => {
  it("is refused if it isn't what was asked for", async () => {
    const wrong: unknown[] = [
      null, [], "a", {}, row({ id: "b" }), row({ id: ".." }), row({ title: 1 }), row({ current: "x" }),
      row({ updatedAt: "yesterday" }), row({ access: null }), row({ updatedBy: { person: { id: "a" } } }),
    ]
    for (const value of wrong) {
      net.instead = () => json(value)
      expect(await why(client.get("a")), JSON.stringify(value)).toBe("wrong_answer")
    }
    for (const text of ["<html>", ""]) {
      net.instead = () => new Response(text)
      expect(await why(client.get("a"))).toBe("wrong_answer")
    }
  })

  it("can't bring links that do something else, or more rights for agents", async () => {
    const person = { id: "p", name: "Ada", avatar: "http://a.example/1.png" }
    net.instead = () => json(row({
      url: "javascript:alert(1)", owner: person, later: 1, access: { can: ["read", "fly"], agents: ["read", "write"], visibleTo: "all" },
    }))
    const { url, owner, access, ...rest } = await client.get("a")
    expect([url, owner]).toEqual([undefined, { id: "p", name: "Ada" }])
    expect(access).toEqual({ can: ["read"], agents: ["read"], visibleTo: "private" })
    expect(rest).not.toHaveProperty("later")
    net.instead = () => json(row({ url: "https://memory.example/a" }))
    expect((await client.get("a")).url).toBe("https://memory.example/a")
  })

  it("is read only up to a limit", async () => {
    let sent = 0
    const endless = () => new ReadableStream<Uint8Array<ArrayBuffer>>({
      pull: (controller) => {
        sent += 1 << 20
        controller.enqueue(new Uint8Array(1 << 20).fill(32))
      },
    })
    net.instead = () => new Response(endless())
    expect(await why(client.get("a"))).toBe("wrong_answer")
    expect(sent).toBeLessThan(20 << 20)
    expect(await why(client.readVersion("a", hashOf("a")))).toBe("wrong_answer")
    expect(await why(discover("memory.example", net))).toBe("wrong_answer")
    const file = await client.openFile("a", { sha256: hashOf("a"), size: 5 })
    expect(await why(textOf(file))).toBe("invalid")
  })

  it("is only used if the hash is right", async () => {
    const { artifact } = await client.publish({ space: "team/1", ...page("hello") })
    const file = { sha256: hashOf("hello"), size: 5 }
    net.instead = ({ url }) => (url.includes("/files/") ? new Response("hallo") : url.includes("/versions/") ? new Response("{}") : undefined)
    expect(await why(textOf(await client.openFile(artifact.id, file)))).toBe("invalid")
    expect(await why(client.readVersion(artifact.id, artifact.current))).toBe("wrong_answer")
  })

  it("has its text cleaned in errors", async () => {
    const detail = `No.\n\u001b[31m\u202e${"a".repeat(5000)}`
    net.instead = () => json({ code: "made_up", detail }, 403)
    const error = await client.get("a").catch((thrown: Error) => thrown) as Error
    expect(error).toMatchObject({ code: "not_allowed" })
    expect(error.message).toHaveLength(1000)
    expect(error.message).toMatch(/^No\. \[31m a+$/)
    net.instead = () => new Response("<h1>Forbidden", { status: 403 })
    expect(await why(client.get("a"))).toBe("not_allowed")
    net.instead = () => new Response("I'm a teapot", { status: 418 })
    expect(await why(client.get("a"))).toBe("wrong_answer")
  })
})

it("can't be led to another address by an ID", async () => {
  const before = net.seen.length
  for (const id of ["..", ".", "", "a\n"]) {
    expect(await why(client.get(id)), id).toBe("not_found")
    expect(await why(client.deleteArtifact(id)), id).toBe("not_found")
    expect(await why(client.publish({ space: id, ...page("1") })), id).toBe("not_found")
  }
  expect(await why(client.deleteVersion("a", ".."))).toBe("not_found")
  expect(net.seen).toHaveLength(before)
  await why(client.get("../../me?x#y"))
  expect(net.seen.at(-1)?.url).toBe(`${HOME}/common-artifacts/v1/artifacts/..%2F..%2Fme%3Fx%23y`)
})
