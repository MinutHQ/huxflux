import type { Page } from "playwright"
import { afterAll, beforeAll, describe, expect, it } from "vitest"

import { World } from "./world.ts"

let world: World

beforeAll(async () => {
  world = await World.start()
})
afterAll(() => world.stop())

const ask = (page: Page, probe = `${world.view}/probe/`) =>
  page.evaluate((address) => window.canShowPages(address), probe)

/** A browser that ignores something is played by taking it out of the answers. */
async function askWithout(change: (name: string, value: string) => string | undefined): Promise<boolean> {
  const page = await world.open(world.app)
  await page.route("**/probe/**", async (route) => {
    const answer = await route.fetch()
    const headers = Object.entries(answer.headers()).flatMap(([name, value]) => {
      const kept = change(name, value)
      return kept === undefined ? [] : [[name, kept] as const]
    })
    await route.fulfill({ response: answer, headers: Object.fromEntries(headers) })
  })
  const isSafe = await ask(page)
  await page.context().close()
  return isSafe
}

const without = (pattern: RegExp) => (name: string, value: string) =>
  name === "content-security-policy" ? value.replace(pattern, "") : value

describe("asking whether a browser enforces the rules", () => {
  it("says yes for this one, also through the same steps as the tests below", async () => {
    const page = await world.open(world.app)
    expect(await ask(page)).toBe(true)
    expect(await page.locator("iframe").count()).toBe(0)
    await page.context().close()
    expect(await askWithout((_, value) => value)).toBe(true)
  })

  it("says no if the browser doesn't know the header against connections", async () => {
    expect(await askWithout((name, value) => (name === "connection-allowlist" ? undefined : value))).toBe(false)
    // Also if it stops WebRTC in another way, because a page can still look up names.
    expect(await askWithout((_, value) => (value === "()" ? undefined : value))).toBe(false)
  })

  it("says no if WebRTC gets through although the header is known", async () => {
    const onlyStrict = (name: string, value: string) =>
      name === "connection-allowlist" && value !== "()" ? undefined : value
    expect(await askWithout(onlyStrict)).toBe(false)
  })

  it("says no if a page can load from elsewhere, or leave", async () => {
    expect(await askWithout(without(/connect-src[^;]*;|default-src[^;]*;/g))).toBe(false)
    expect(await askWithout(without(/frame-src[^;]*;|default-src[^;]*;/g))).toBe(false)
  })

  it("says no if nothing answers", async () => {
    const page = await world.open(world.app)
    expect(await ask(page, "http://127.0.0.1:1/probe/")).toBe(false)
    expect(await ask(page, "nonsense")).toBe(false)
    await page.context().close()
  })

  it("says no if WebRTC doesn't work at all, because then nobody can tell", async () => {
    const page = await world.open(world.app)
    await page.evaluate(() => Reflect.deleteProperty(window, "RTCPeerConnection"))
    expect(await ask(page)).toBe(false)
    await page.context().close()
  })
})
