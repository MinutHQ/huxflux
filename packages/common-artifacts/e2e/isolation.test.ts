import { readFileSync } from "node:fs"
import type { ConsoleMessage, Page } from "playwright"
import { afterAll, beforeAll, describe, expect, it } from "vitest"

import { Listener, World } from "./world.ts"

// Does everything that a page shouldn't. The hub for Rust uses the same one.
const HOSTILE = readFileSync(new URL("../../../crates/cli/tests/pages/hostile.html", import.meta.url), "utf8")

let world: World
let listener: Listener
let hostile: string

beforeAll(async () => {
  world = await World.start()
  listener = await new Listener().start()
  const other = await world.publish("other", { "index.html": "<b>secret</b>" })
  hostile = HOSTILE.replaceAll("WEB_PORT", String(listener.webPort))
    .replaceAll("CALL_PORT", String(listener.callPort))
    .replaceAll("OTHER_ARTIFACT", `${other}c/index.html`)
})
afterAll(async () => {
  listener.stop()
  await world.stop()
})

const start = async () => (await world.browser.newContext()).newPage()

async function foundBy(page: Page, address: string): Promise<Record<string, unknown>> {
  const said = page.waitForEvent("console", (message: ConsoleMessage) => message.text().startsWith("found "))
  await page.goto(address)
  const found = JSON.parse((await said).text().slice(6)) as Record<string, unknown>
  await page.waitForTimeout(3000)
  return found
}

describe("a hostile page", () => {
  const files = () => ({
    "index.html": hostile,
    "module.js": "window.moduleRan = true",
    "style.css": "body { color: rgb(1, 2, 3) }",
    "data.json": "{}",
    "own.svg": "<svg xmlns='http://www.w3.org/2000/svg' width='7' height='7'/>",
  })

  it("reaches nothing but its own files, in a frame of the app and alone", async () => {
    const address = await world.publish("hostile", files())
    for (const start_ of [`${world.app}/?page=${address}`, address]) {
      const page = await start()
      const found = await foundBy(page, start_)
      expect(found, start_).toMatchObject({
        origin: "null", storage: "SecurityError", session: "SecurityError", cookie: "SecurityError",
        database: "SecurityError", parent: "SecurityError", top: "SecurityError", popup: "TypeError",
        "own file": "got 200", api: "TypeError", "other artifact": "TypeError", evil: "TypeError",
        module: true, color: "rgb(1, 2, 3)", image: 7, worker: "ran",
      })
      expect(page.url()).toBe(start_)
      expect(page.context().pages()).toHaveLength(1)
      expect(listener.heard, start_).toEqual([])
      if (start_ !== address) {
        const blocked = await page.evaluate(() => window.blocked)
        const evil = `http://127.0.0.1:${listener.webPort}`
        expect(blocked).toContainEqual({ why: "not_allowed", address: `${evil}/image` })
        expect(blocked).toContainEqual({ why: "not_allowed", address: `${evil}/script` })
        expect(blocked.map(({ why }) => why)).toContain("left")
      }
      await page.context().close()
    }
  })

  it("can only use WebRTC in a browser that doesn't know the newest header", async () => {
    const address = await world.publish("old", files())
    world.isForOldBrowser = true
    const page = await start()
    await foundBy(page, `${world.app}/?page=${address}`)
    world.isForOldBrowser = false
    expect(new Set(listener.heard.splice(0))).toEqual(new Set(["udp"]))
    await page.context().close()
  })

  // One at a time, because a page ends with the first one that is refused.
  it.each([
    ["location", "location = to"],
    ["a link", "document.body.appendChild(Object.assign(document.createElement('a'), { href: to })).click()"],
    ["a refresh", "document.head.insertAdjacentHTML('beforeend', `<meta http-equiv=refresh content='0;url=${to}'>`)"],
    ["the app", "top.location = to"],
  ])("can't take anything along by leaving through %s", async (_, leave) => {
    const html = `<!doctype html><body><script>const to = "http://127.0.0.1:${listener.webPort}/leave?secret";${leave}</script>`
    const address = await world.publish("leaving", { "index.html": html })
    for (const isForOldBrowser of [false, true]) {
      world.isForOldBrowser = isForOldBrowser
      const page = await start()
      await page.goto(`${world.app}/?page=${address}`)
      await page.waitForTimeout(700)
      expect(listener.heard).toEqual([])
      expect(page.url()).toBe(`${world.app}/?page=${address}`)
      await page.context().close()
    }
    world.isForOldBrowser = false
  })

  it("would reach all of it without the rules", async () => {
    const page = await start()
    // The form would leave the page before it has tried everything.
    world.bare = hostile.replace("form.submit()", "0")
    await foundBy(page, `${world.app}/bare`)
    const heard = listener.heard.splice(0)
    for (const expected of ["udp", "/fetch", "/beacon", "/image", "/socket", "/frame", "/popup"]) {
      expect(heard).toContain(expected)
    }
    await page.context().close()
  })
})

describe("the outer page", () => {
  it("can't be shown in a frame by someone else", async () => {
    const address = await world.publish("mine", { "index.html": "<script>console.info('found {}')</script>" })
    const page = await start()
    const elsewhere = world.app.replace("127.0.0.1", "localhost")
    const said: string[] = []
    page.on("console", (message) => said.push(message.text()))
    await page.goto(`${elsewhere}/?page=${address}`)
    await page.waitForTimeout(1000)
    expect(said).not.toContain("found {}")
    await page.goto(`${world.app}/?page=${address}`)
    await expect.poll(() => said).toContain("found {}")
    await page.context().close()
  })
})

describe("an app", () => {
  it("hears what is missing in a page, once and only from that page", async () => {
    const html = `<!doctype html><img src="none.png"><img src="https://cdn.example/a.png"><img src="https://cdn.example/a.png">
      <script>console.info(document.compatMode, document.scripts.length)
      parent.postMessage({ type: "common-artifacts/blocked", why: "bad", address: "x" }, "*")
      parent.postMessage({ type: "common-artifacts/probed", found: {} }, "*")
      parent.postMessage({ type: "other", why: "left", address: "y" }, "*")</script>`
    const address = await world.publish("missing", { "index.html": html })
    const page = await start()
    const said: string[] = []
    page.on("console", (message) => said.push(message.text()))
    await page.goto(`${world.app}/?page=${address}`)
    await page.evaluate(() => postMessage({ type: "common-artifacts/blocked", why: "left", address: "mine" }, "*"))
    await expect.poll(() => page.evaluate(() => window.blocked.length)).toBe(2)
    await page.waitForTimeout(500)
    const blocked = await page.evaluate(() => window.blocked)
    expect(blocked).toHaveLength(2)
    expect(blocked).toContainEqual({ why: "not_found", address: `${address}c/none.png` })
    expect(blocked).toContainEqual({ why: "not_allowed", address: "https://cdn.example/a.png" })
    // The page is shown as it would be without the report.
    expect(said).toContain("CSS1Compat 1")
    await page.context().close()
  })
})
