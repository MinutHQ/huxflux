import { afterAll, beforeAll, describe, expect, it } from "vitest"
import type { Page } from "playwright"
import { until, World } from "./world"

let world: World
beforeAll(async () => void (world = await World.start()))
afterAll(() => world?.stop())

const get = (page: Page, path: string) =>
  page.evaluate(async (path) => {
    const answer = await window.hub.fetch(path)
    return { status: answer.status, content: (await answer.json()) as Record<string, unknown> }
  }, path)

/** The code of the error that this ends with. */
const failure = (page: Page, link: string) =>
  page.evaluate((link) => window.client.pair(link, "x").then(() => "none", (error: unknown) => window.client.codeOf(error)), link)

const follow = (page: Page) =>
  page.evaluate(() => {
    window.events = []
    void window.hub.follow({
      topics: ["client"],
      onEvent: (event) => window.events.push(event),
      onReset: () => Promise.resolve(undefined),
      onConnected: (isConnected) => (window.isConnected = isConnected),
    })
  })

const names = (page: Page) => page.evaluate(() => window.events.map(({ data }) => (data as { name: string }).name))

describe("a page behind a relay", () => {
  it("pairs by opening a link, and keeps its access", async () => {
    const shown = await world.huxflux("remote", "--page", world.pageUrl)
    const page = await world.page(shown.slice(shown.indexOf("#") + 1))
    const link = (await page.evaluate(() => window.link))!
    expect(shown).toBe(await page.evaluate(([page, link]) => window.client.pageLink(page!, link!), [world.pageUrl, link]))
    expect(await page.evaluate(() => window.addressAtStart)).toBe(world.pageUrl)
    await page.evaluate(async () => void (window.hub = await window.client.pair(window.link!, "my browser")))
    await until(async () => world.sockets.length === 1 && world.sockets[0]!.isClosed())
    const { status, content } = await get(page, "/v1/clients")
    expect(status).toBe(200)
    expect(JSON.stringify(content)).toContain("my browser")

    await page.reload()
    await page.waitForFunction(() => window.client !== undefined)
    await page.evaluate(async () => {
      const [saved] = await window.client.savedHubs()
      window.hub = (await window.client.openHub(saved!.key))!
    })
    expect((await get(page, "/v1/clients")).status).toBe(200)
    expect(await failure(await world.page(), link), "a link works once").toBe("invalid_code")
  })

  it("shows the hub's own errors", async () => {
    const page = await world.paired()
    const { status, content } = await get(page, "/v1/agents/agt_0")
    expect(status).toBe(400)
    expect(content).toHaveProperty("error.code")
    expect((await get(page, "/v1/nothing")).status).toBe(404)
  })

  it("answers many requests at once", async () => {
    const page = await world.paired()
    const found = await page.evaluate(() => Promise.all(Array.from({ length: 40 }, async () => (await window.hub.fetch("/v1/clients")).status)))
    expect(found).toEqual(Array.from({ length: 40 }, () => 200))
  })

  it("follows events, and misses none while the relay restarts", async () => {
    const page = await world.paired()
    await follow(page)
    await page.waitForFunction(() => window.isConnected)
    await world.addClient("one")
    await page.waitForFunction(() => window.events.length === 1)
    await world.stopRelay()
    await page.waitForFunction(() => !window.isConnected)
    await world.addClient("two")
    await world.startRelay()
    await page.waitForFunction(() => window.events.length === 2, undefined, { timeout: 40_000 })
    await world.addClient("three")
    await page.waitForFunction(() => window.events.length === 3)
    expect(await names(page)).toEqual(["one", "two", "three"])
    expect((await get(page, "/v1/clients")).status).toBe(200)
  })

  it("sends a file and gets the same one back", async () => {
    const page = await world.paired()
    const result = await page.evaluate(async () => {
      const file = new Blob(Array.from({ length: 80 }, () => crypto.getRandomValues(new Uint8Array(65_536))))
      const hash = async (blob: Blob) => {
        const digest = await crypto.subtle.digest("SHA-256", await blob.arrayBuffer())
        return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("")
      }
      const own = await hash(file)
      const start = { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ files: [{ hash: own, size: file.size }] }) }
      const { max_part: most } = (await (await window.hub.fetch("/v1/uploads", start)).json()) as { max_part: number }
      const statuses = []
      for (let at = 0; at < file.size; at += most) {
        const part = file.slice(at, at + most)
        const headers = { "content-range": `bytes ${at}-${at + part.size - 1}/${file.size}` }
        statuses.push((await window.hub.fetch(`/v1/uploads/${own}`, { method: "PUT", headers, body: part })).status)
      }
      const back = await window.hub.fetch(`/v1/files/${own}`)
      return { statuses, isSame: (await hash(await back.blob())) === own }
    })
    expect(result.isSame).toBe(true)
    expect(new Set(result.statuses)).toEqual(new Set([200]))
  })

  it("goes on after a request was aborted", async () => {
    const page = await world.paired()
    const aborted = await page.evaluate(async () => {
      const abort = new AbortController()
      const answer = await window.hub.fetch("/v1/events", { signal: abort.signal })
      const reading = answer.body!.getReader().read().then(() => "read", (error: Error) => error.name)
      abort.abort()
      return reading
    })
    expect(aborted).toBe("AbortError")
    expect((await get(page, "/v1/clients")).status).toBe(200)
  })

  it("goes on after the hub said no before it had everything", async () => {
    const page = await world.paired()
    const statuses = await page.evaluate(async () => {
      const body = new Blob([new Uint8Array(30_000_000)])
      const refused = await window.hub.fetch(`/v1/uploads/${"0".repeat(64)}`, { method: "PUT", body }).then(({ status }) => status, window.client.codeOf)
      // Nothing repeats this one, so it fails if it uses a connection that has the rest of the file on it.
      const command = { method: "POST", headers: { "content-type": "application/json" }, body: '{"device":"client"}' }
      return [refused, (await window.hub.fetch("/v1/pairing-codes", command)).status]
    })
    expect([400, "connection_lost"]).toContain(statuses[0])
    expect(statuses[1]).toBe(200)
  })

  it("refuses another hub at the same address", async () => {
    const link = await world.huxflux("remote")
    const other = link.replace(/key=[^&]+/, `key=${Buffer.alloc(32, 7).toString("base64url")}`)
    expect(await failure(await world.page(), other)).toBe("not_secure")
    expect(await failure(await world.page(), link.replace(/hub=\w+/, "hub=none"))).toBe("relay_unavailable")
    expect(await failure(await world.page(), "https://example.com")).toBe("invalid_link")
  })

  it("is cut off at once when the user removes it", async () => {
    const page = await world.paired()
    await follow(page)
    await page.waitForFunction(() => window.isConnected)
    const id = await page.evaluate(() => window.hub.client)
    await page.evaluate(() => {
      const events = window.hub.follow({ onEvent: () => {}, onReset: () => Promise.resolve(undefined) })
      Object.assign(window, { ended: events.then(() => "none", (error: unknown) => window.client.codeOf(error)) })
    })
    await world.direct(`/v1/clients/${id}`, { method: "DELETE" })
    await page.waitForFunction(() => !window.isConnected)
    expect(await page.evaluate(() => (window as unknown as { ended: Promise<string> }).ended)).toBe("not_paired")
    const { status, content } = await get(page, "/v1/clients")
    expect([status, (content.error as { code: string }).code]).toEqual([403, "not_paired"])
  })

  it("can remove itself", async () => {
    const page = await world.paired("leaving")
    await page.evaluate(() => window.hub.disconnect())
    expect(await page.evaluate(() => window.client.savedHubs())).toEqual([])
    expect(JSON.stringify(await world.direct("/v1/clients"))).not.toContain("leaving")
  })

  it("keeps its secrets out of plain storage", async () => {
    const page = await world.paired()
    const { rows, isLocked } = await page.evaluate(async () => {
      const opening = indexedDB.open("huxflux-relay")
      await new Promise((resolve) => (opening.onsuccess = resolve))
      const all = (name: string) => {
        const request = opening.result.transaction(name).objectStore(name).getAll()
        return new Promise<unknown[]>((resolve) => (request.onsuccess = () => resolve(request.result as unknown[])))
      }
      const [lock] = (await all("locks")) as CryptoKey[]
      const isLocked = await crypto.subtle.exportKey("raw", lock!).then(() => false, () => true)
      return { rows: (await all("hubs")).map((row) => Object.keys(row as object).sort()), isLocked }
    })
    expect(rows).toEqual([["client", "hub", "iv", "key", "relay", "sealed"]])
    expect(isLocked).toBe(true)
  })

  it("shows the relay nothing", async () => {
    world.seen.length = 0
    const page = await world.paired("a very secret name")
    const { content } = await get(page, "/v1/clients")
    expect(JSON.stringify(content)).toContain("a very secret name")
    const seen = Buffer.concat(world.seen)
    expect(seen.length).toBeGreaterThan(1000)
    for (const secret of ["a very secret name", "/v1/", "HTTP/1.1", "Bearer", "authorization"]) {
      expect(seen.includes(secret), secret).toBe(false)
    }
  })
})
