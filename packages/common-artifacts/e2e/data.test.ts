import type { Page } from "playwright"
import { afterAll, beforeAll, expect, it } from "vitest"

import { World } from "./world.ts"

const PAGE = `<!doctype html><body><script>
const heard = window.heard = []
const waiting = new Map()
let count = 0
const call = window.call = (method, params) => new Promise((resolve) => {
  waiting.set(++count, resolve)
  parent.postMessage({ jsonrpc: "2.0", id: count, method, params }, "*")
})
addEventListener("message", ({ source, data }) => {
  if (source !== parent || data.jsonrpc !== "2.0") return
  if (waiting.has(data.id)) waiting.get(data.id)(data.result ?? data.error.data.code)
  else heard.push(data)
})
</script>`

let world: World
beforeAll(async () => { world = await World.start() })
afterAll(() => world.stop())

async function open(name: string): Promise<{ app: Page; run: <T>(code: string) => Promise<T> }> {
  const address = await world.publish(name, { "index.html": PAGE })
  const app = await world.open(`${world.app}/?page=${address}`)
  const isInner = (url: string) => url.startsWith(`${address}c/`)
  await expect.poll(() => app.frames().some((frame) => isInner(frame.url()))).toBe(true)
  const inner = app.frames().find((frame) => isInner(frame.url()))
  await inner?.waitForFunction("window.call")
  return { app, run: async (code) => (await inner?.evaluate(code)) as never }
}

it("a page saves data and hears of changes, through both frames", async () => {
  const { app, run } = await open("saving")
  expect(await run(`call("artifacts/start", { versions: [1] })`)).toEqual({ version: 1, can: ["read", "use"], features: ["data"], me: { id: "p_1" } })
  await run(`call("artifacts/data/list", { collection: "votes" })`)
  await run(`call("artifacts/data/follow", { collection: "votes" })`)
  const saved = await run(`call("artifacts/data/add", { collection: "votes", value: { choice: "blue" }, key: "1" })`)
  expect(saved).toMatchObject({ value: { choice: "blue" }, rev: 1 })
  expect(await run(`call("artifacts/data/add", { collection: "other", value: 1, key: "2" })`)).toBe("not_found")
  await expect.poll(() => run("heard"), { timeout: 5000 }).toEqual([
    { jsonrpc: "2.0", method: "artifacts/data/changed", params: { collection: "votes", changed: [saved], removed: [] } },
  ])
  await app.context().close()
})

it("only the page in the frame is answered, and only what it may say goes through", async () => {
  const { app, run } = await open("alone")
  await app.evaluate(() => {
    window.said = []
    addEventListener("message", ({ data }) => window.said.push(data))
    // The app talks to itself, as another frame could to it.
    postMessage({ jsonrpc: "2.0", id: "self", method: "artifacts/start", params: { versions: [1] } }, "*")
  })
  await run(`parent.postMessage({ jsonrpc: "2.0", id: 8, method: "ui/open" }, "*"), parent.postMessage({ token: 1 }, "*")`)
  await run(`call("artifacts/start", { versions: [1] })`)
  expect(await app.evaluate(() => window.said.map((data) => (data as { id?: unknown }).id))).toEqual(["self", 1])
  await app.evaluate(() => window.stopPage())
  await run(`void call("artifacts/start", { versions: [1] })`)
  await app.waitForTimeout(300)
  expect(await run("[count, waiting.size, heard.length]")).toEqual([2, 2, 0])
  await app.context().close()
})
