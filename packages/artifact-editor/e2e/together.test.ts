import { spawn, type ChildProcess } from "node:child_process"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"
import { chromium, type Browser, type BrowserContext, type Locator, type Page } from "playwright"
import { afterAll, beforeAll, expect, test } from "vitest"

const programs = process.env.HUXFLUX_PROGRAMS ?? fileURLToPath(new URL("../../../target/debug", import.meta.url))
let browser: Browser
let trying: ChildProcess
let address = ""

/** The same command as in the guide, with the example hub, its agent and its machine. */
beforeAll(async () => {
  const env = { ...process.env, HUXFLUX_EXAMPLE: join(programs, "huxflux-example"), LISTEN: "127.0.0.1:0", PORT: "0" }
  const script = fileURLToPath(new URL("../pages/try.ts", import.meta.url))
  trying = spawn(process.execPath, [script], { env, stdio: ["ignore", "pipe", "inherit"] })
  for await (const line of createInterface({ input: trying.stdout! })) {
    if (line.startsWith("http")) address = line
    if (address) break
  }
  browser = await chromium.launch()
})

afterAll(async () => {
  await browser?.close()
  const ended = new Promise((done) => trying.once("exit", done))
  trying.kill("SIGTERM")
  await ended
})

interface Window {
  context: BrowserContext
  page: Page
  text: Locator
  status: Locator
}

async function open(name: string): Promise<Window> {
  const context = await browser.newContext({ viewport: { width: 900, height: 1400 } })
  const page = await context.newPage()
  await page.goto(`${address}&name=${name}`)
  const text = page.locator(".cm-content")
  await text.waitFor()
  return { context, page, text, status: page.getByRole("status") }
}

async function write({ page, text }: Window, after: string, words: string): Promise<void> {
  await text.getByText(after).first().click()
  await page.keyboard.press("End")
  await page.keyboard.type(words)
}

const reads = (window: Window) => expect.poll(() => window.text.innerText(), { timeout: 20_000 })

test("two windows edit with an agent, and one of them loses its connection", async () => {
  const one = await open("Laptop")
  const other = await open("Phone")
  await expect.poll(() => one.page.locator(".person").allTextContents()).toEqual([expect.stringContaining("Phone")])
  await write(one, "Tent", " for three")
  await write(other, "Boat to", " at noon")
  await reads(other).toContain("Tent for three")
  await reads(one).toContain("Boat to the other side at noon")
  await expect.poll(() => one.page.locator(".editor-caret-name").textContent()).toContain("Phone")

  await one.page.getByRole("button", { name: "Agent makes a new version" }).click()
  await write(other, "Friday", " Write this while the agent works.")
  await reads(one).toContain("Spring trip to the lake")
  await reads(other).toContain("Head torches")
  for (const window of [one, other]) {
    await reads(window).toContain("while the agent works.")
    await reads(window).toContain("Tent for three")
    await reads(window).toContain("at noon")
  }

  await one.context.setOffline(true)
  await write(one, "Two hours", " Written away.")
  await write(other, "The boat only", " Written meanwhile.")
  await expect.poll(() => one.status.textContent(), { timeout: 20_000 }).toBe("Changes wait here")
  await one.context.setOffline(false)
  await reads(one).toContain("Written meanwhile.")
  await reads(other).toContain("Written away.")
  const all = () => Promise.all([one, other].map(({ page }) => page.evaluate(() => window.shown()[0])))
  await expect.poll(async () => new Set(await all()).size).toBe(1)

  await one.page.getByRole("button", { name: "Undo" }).click()
  await reads(other).not.toContain("Written away.")
  await reads(one).toContain("Written meanwhile.")
  await one.context.close()
  await other.context.close()
})

test("what was written offline arrives after the window was closed", async () => {
  const [one, other] = [await open("Laptop"), await open("Phone")]
  await one.context.setOffline(true)
  await write(one, "Saturday", " Kept here.")
  await expect.poll(() => one.status.textContent(), { timeout: 20_000 }).toBe("Changes wait here")
  await one.page.close()
  await one.context.setOffline(false)
  await reads(other).not.toContain("Kept here.")
  const again = await one.context.newPage()
  await again.goto(`${address}&name=Laptop`)
  await reads(other).toContain("Kept here.")
  await reads({ ...one, page: again, text: again.locator(".cm-content") }).toContain("Kept here.")
  expect(await again.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("artifact-editor")))).toEqual([])
  await one.context.close()
  await other.context.close()
})

test("a change is in the other window soon", async () => {
  const [one, other] = [await open("Laptop"), await open("Phone")]
  const times: number[] = []
  await one.text.click()
  for (let round = 0; round < 20; round += 1) {
    const word = `w${round}x`
    const seen = other.page.waitForFunction((word) => document.querySelector(".cm-content")?.textContent?.includes(word), word)
    const begun = performance.now()
    await one.page.keyboard.insertText(word)
    await seen
    times.push(performance.now() - begun)
  }
  times.sort((a, b) => a - b)
  console.info(`from one window to the other: ${times[10]?.toFixed(0)} ms in the middle, ${times[18]?.toFixed(0)} ms at the slow end`)
  expect(times[10]).toBeLessThan(1000)
})
