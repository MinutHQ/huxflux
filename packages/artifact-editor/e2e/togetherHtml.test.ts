import { chromium, type Browser, type BrowserContext, type FrameLocator, type Page } from "playwright"
import { afterAll, beforeAll, expect, test } from "vitest"

/** On a Mac, the key End only scrolls. */
const END = process.platform === "darwin" ? "Meta+ArrowRight" : "End"

import { PAGE, cabinFiles } from "../pages/cabin.ts"
import { tryIt, type Trying } from "./trying.ts"

let browser: Browser
let trying: Trying

beforeAll(async () => {
  trying = await tryIt("--page")
  browser = await chromium.launch()
})

afterAll(async () => {
  await browser?.close()
  await trying?.end()
})

interface Window {
  context: BrowserContext
  page: Page
  frame: FrameLocator
}

async function open(name: string): Promise<Window> {
  const context = await browser.newContext({ viewport: { width: 900, height: 1600 } })
  const page = await context.newPage()
  await page.goto(`${trying.address}&name=${name}`)
  const frame = page.frameLocator("iframe.editor-page")
  await frame.getByText("The cabin by the lake").waitFor()
  return { context, page, frame }
}

async function write({ page, frame }: Window, after: string, words: string): Promise<void> {
  await frame.getByText(after).first().click()
  await page.keyboard.press(END)
  await page.keyboard.type(words)
}

const reads = ({ frame }: Window) => expect.poll(() => frame.locator("body").innerText(), { timeout: 20_000 })

/** The newest version at the hub, as the file that an agent gets. */
async function saved(): Promise<string> {
  const given = new URLSearchParams(new URL(trying.address).hash.slice(1))
  const [hub, token, artifact] = ["hub", "token", "artifact"].map((name) => given.get(name))
  const ask = (path: string) => fetch(hub + path, { headers: { authorization: `Bearer ${token}` } })
  const { data } = (await (await ask(`/v1/artifacts/${artifact}`)).json()) as { data: { versions: Array<{ number: number }> } }
  const { files } = (await (await ask(`/v1/artifacts/${artifact}/versions/${data.versions.at(-1)?.number}`)).json()) as { files: Array<{ path: string; sha256: string }> }
  return (await ask(`/v1/files/${files.find(({ path }) => path === "index.html")?.sha256}`)).text()
}

test("two windows edit a page with an agent, and only what they did is different in the file", async () => {
  const [one, other] = [await open("Laptop"), await open("Phone")]
  await expect.poll(() => one.frame.locator("img").evaluate((image: HTMLImageElement) => image.naturalWidth)).toBeGreaterThan(0)
  await write(one, "Stove", " and oven")
  await write(other, "Saturday", " evening")
  await reads(other).toContain("Stove and oven")
  await reads(one).toContain("Saturday evening")

  await one.page.getByRole("button", { name: "Agent makes a new version" }).click()
  await other.frame.getByText("Lamp").click()
  await other.page.getByRole("button", { name: "Select what is around it" }).click()
  await other.page.getByRole("button", { name: "Move up" }).click()
  await write(other, "Lamp", "s")
  for (const window of [one, other]) {
    await reads(window).toContain("for three nights")
    await reads(window).toContain("Bring a torch")
    await reads(window).toMatch(/Lamps[\s\S]*Stove and oven/)
  }

  await one.context.setOffline(true)
  await write(one, "Takes an hour", " Written away.")
  await write(other, "Dry wood", " Written meanwhile.")
  await expect.poll(() => one.page.getByRole("status").textContent(), { timeout: 20_000 }).toBe("Changes wait here")
  await one.context.setOffline(false)
  await reads(one).toContain("Written meanwhile.")
  await reads(other).toContain("Written away.")
  await one.context.close()
  await other.context.close()

  const agent = cabinFiles(1)["index.html"]!
  const lamp = '      <div class=card><h3>Lamp</h3><p>Oil &amp; matches on the shelf.</div>\n'
  const stove = '      <div class=card><h3>Stove</h3><p>Dry wood is behind the door.</div>\n'
  const expected = agent
    .replace(stove + lamp, (lamp + stove).replace("Lamp<", "Lamps<").replace("Stove<", "Stove and oven<").replace("door.", "door. Written meanwhile."))
    .replace("get hot.", "get hot. Written away.")
    .replace("Saturday", "Saturday evening")
  await expect.poll(saved, { timeout: 30_000 }).toBe(expected)
  expect(PAGE).toContain(stove + lamp)
})

test("a change of a page is in the other window soon", async () => {
  const [one, other] = [await open("Laptop"), await open("Phone")]
  const times: number[] = []
  await one.frame.getByText("Ten minutes").click()
  const inner = other.page.frames().at(-1)!
  for (let round = 0; round < 20; round += 1) {
    const word = `w${round}x`
    const begun = performance.now()
    await one.page.keyboard.insertText(word)
    await expect.poll(() => inner.evaluate((word) => document.body.textContent?.includes(word), word), { interval: 2 }).toBe(true)
    times.push(performance.now() - begun)
  }
  times.sort((a, b) => a - b)
  console.info(`from one page to the other: ${times[10]?.toFixed(0)} ms in the middle, ${times[18]?.toFixed(0)} ms at the slow end`)
  expect(times[10]).toBeLessThan(1000)
})
