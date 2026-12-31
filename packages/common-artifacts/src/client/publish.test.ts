import { beforeEach, describe, expect, it } from "vitest"

import { hashContent, sha256 } from "../format/index.ts"
import { json, Net, page, why } from "./client.fixture.ts"
import type { Client } from "./index.ts"

let net: Net
let client: Client

beforeEach(async () => {
  net = new Net()
  client = await net.client()
})

const files = ["a", "b", "c"].map((name) => ({ path: `${name}.txt`, content: `content of ${name}` }))
const publication = { title: "Three files", text: "a", files }
const countOf = (method: string, part: string) => net.seen.filter((one) => one.method === method && one.url.includes(part)).length
const lose = () => { throw new TypeError("connection lost") }

/** Loses the request with this number, before it arrives or on its way back. */
function loseOne(number: number, when: "before" | "after"): void {
  let count = 0
  const next = () => (++count === number ? lose() : undefined)
  if (when === "before") net.instead = next
  else net.after = (answer) => next() ?? answer
}

describe("a lost connection", () => {
  it.each(["before", "after"] as const)("does no harm, whichever request it hits (%s it arrives)", async (when) => {
    for (let number = 1; number <= 5; number++) {
      net = new Net()
      client = await net.client()
      loseOne(number, when)
      const { artifact } = await client.publish({ space: "team/1", ...publication })
      expect(net.waits, `request ${number}`).toEqual([1000])
      loseOne(number, when)
      await client.publish({ artifact: artifact.id, basedOn: artifact.current, ...publication, title: "Next" })
      loseOne(99, when)
      expect((await client.list()).items.map(({ title }) => title)).toEqual(["Next"])
      expect((await client.listVersions(artifact.id)).items).toHaveLength(2)
      expect(net.host.files.count).toBe(3)
    }
  })

  it("for longer can be continued later, without sending files again", async () => {
    const input = { space: "team/1", key: "saved-before", ...publication }
    net.after = (answer, { url }) => (url.endsWith("/artifacts") ? lose() : answer)
    expect(await why(client.publish(input))).toBe("unreachable")
    expect(net.waits).toEqual([1000, 2000, 4000])
    expect(countOf("PUT", "/files/")).toBe(3)
    net.after = (answer) => answer
    const { result } = await (await net.client()).publish(input)
    expect(result).toBe("repeated")
    expect(countOf("PUT", "/files/")).toBe(3)
    expect((await client.list()).items).toHaveLength(1)
  })

  it("isn't taken for a conflict if someone else published right after", async () => {
    const { artifact } = await client.publish({ space: "team/1", ...page("1") })
    const kim = await net.client({ token: "kim-token" })
    net.host.store.share(artifact.id, "u-kim", ["read", "write"])
    const next = { artifact: artifact.id, basedOn: artifact.current, ...page("2") }
    let isLost = false
    net.after = async (answer, { method, url }) => {
      if (isLost || method !== "POST" || !url.endsWith("/versions")) return answer
      isLost = true
      const { current } = await answer.json() as { current: string }
      await kim.publish({ artifact: artifact.id, basedOn: current, ...page("3", "Kim's") })
      return lose()
    }
    const { result, artifact: now } = await client.publish(next)
    expect([result, now.title]).toEqual(["added", "Kim's"])
    expect(await why(kim.publish({ ...next, ...page("2") }))).toBe("conflict")
    expect(await why(client.publish({ ...next, ...page("4") }))).toBe("conflict")
  })

  it("ends at once if the caller stops", async () => {
    const stop = new AbortController()
    net.instead = () => {
      stop.abort(new Error("stopped"))
      return lose()
    }
    await expect(client.publish({ space: "team/1", ...page("1") }, { signal: stop.signal })).rejects.toThrow("stopped")
    expect(net.waits).toEqual([])
  })
})

it("waits as long as the home says, but not for hours", async () => {
  const limited = (seconds: string) => json({ code: "rate_limited" }, 429, { "retry-after": seconds })
  let left = 2
  net.instead = () => (left-- > 0 ? limited("7") : undefined)
  await client.me()
  expect(net.waits).toEqual([7000, 7000])
  net.instead = () => limited("3600")
  await expect(client.me()).rejects.toMatchObject({ code: "rate_limited", details: { retryAfterSeconds: 3600 } })
  expect(net.waits).toHaveLength(2)
  net.instead = () => json({ code: "internal" }, 500)
  expect(await why(client.me())).toBe("internal")
  expect(net.waits).toHaveLength(5)
})

it("doesn't repeat what was refused", async () => {
  net.instead = () => json({ code: "not_allowed" }, 403)
  const before = net.seen.length
  expect(await why(client.publish({ space: "team/1", ...page("1") }))).toBe("not_allowed")
  expect(net.seen).toHaveLength(before + 1)
})

it("sends files again that the home has cleaned up meanwhile", async () => {
  let isFirst = true
  net.instead = ({ url }) => {
    if (!isFirst || !url.endsWith("/artifacts")) return undefined
    isFirst = false
    return json({ code: "missing_files", sha256: [] }, 409)
  }
  expect((await client.publish({ space: "team/1", ...page("1") })).result).toBe("created")
  net.instead = ({ url }) => (url.endsWith("/artifacts") ? json({ code: "missing_files", sha256: ["x"] }, 409) : undefined)
  expect(await why(client.publish({ space: "team/1", ...page("2") }))).toBe("missing_files")
})

it("takes over files of the version before, and says which ones it can't", async () => {
  const { artifact } = await client.publish({ space: "team/1", ...publication })
  const { manifest } = await client.readVersion(artifact.id, artifact.current)
  const next = [...manifest.files, { path: "d.txt", content: "new" }]
  await client.publish({ artifact: artifact.id, basedOn: artifact.current, title: "4", text: "4", files: next })
  expect(countOf("PUT", "/files/")).toBe(4)
  const unknown = { path: "e", type: "a", size: 1, sha256: "e".repeat(64) }
  await expect(client.publish({ space: "team/1", ...publication, files: [unknown] }))
    .rejects.toMatchObject({ code: "missing_files", details: { sha256: [unknown.sha256] } })
})

it("asks before sending anything if it's too large, or if the home takes nothing", async () => {
  const limits = { fileBytes: 3, versionBytes: 9, files: 9, manifestBytes: 999 }
  const small = await net.client({ home: await net.home({ limits }) })
  const closed = await net.client({ home: await net.home({ features: [] }) })
  const before = net.seen.length
  expect(await why(small.publish({ space: "team/1", ...page("1234") }))).toBe("too_large")
  expect(await why(closed.publish({ space: "team/1", ...page("1") }))).toBe("not_allowed")
  expect(net.seen).toHaveLength(before)
})

it("sends files to the storage of the home without the token, and only files that it has", async () => {
  const { sha256: hash } = await hashContent("1")
  const place = "https://files.example/a?key=1"
  let sent = ""
  const uploads = { [hash]: { url: place, headers: { "x-check": hash } } }
  net.instead = async (request) => {
    if (request.url.endsWith("/missing")) return json({ sha256: [hash, "f".repeat(64)], uploads })
    if (request.url !== place) return json({ code: "internal" }, 500)
    sent = await request.text()
    return new Response(null)
  }
  await why(client.publish({ space: "team/1", ...page("1") }))
  const upload = net.seen.find(({ url }) => url === place)
  expect([sent, upload?.method, upload?.token, upload?.headers.get("x-check")]).toEqual(["1", "PUT", null, hash])
  expect(net.seen.some(({ url }) => url.includes("f".repeat(64)))).toBe(false)
  uploads[hash] = { url: "https://192.168.0.1/", headers: { "x-check": "" } }
  expect(await why(client.publish({ space: "team/1", ...page("1") }))).toBe("bad_address")
})

it("notices if the answer is about something else", async () => {
  const other = sha256(new Uint8Array())
  net.after = async (answer, { method, url }) =>
    method === "POST" && url.endsWith("/artifacts") ? json({ ...await answer.json() as object, current: other }, 201) : answer
  expect(await why(client.publish({ space: "team/1", ...page("1") }))).toBe("wrong_answer")
})
