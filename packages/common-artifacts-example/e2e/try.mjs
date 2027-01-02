// Two people and the pretend agent, in a real browser. Starts the server on its own port. `SHOTS=folder` keeps pictures.
import { spawn } from "node:child_process"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { chromium } from "playwright"

const port = 4873
const main = fileURLToPath(new URL("../server/main.ts", import.meta.url))
const server = spawn(process.execPath, [main], { env: { ...process.env, PORT: String(port) }, stdio: ["ignore", "pipe", "inherit"] })
await new Promise((done) => server.stdout.once("data", done))
const browser = await chromium.launch()
const shots = process.env.SHOTS
const problems = []

async function window(name, options = {}) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...options })
  const page = await context.newPage()
  page.setDefaultTimeout(15_000)
  page.on("pageerror", (error) => problems.push(`${name}: ${error.message}`))
  page.on("console", (message) => message.type() === "error" && problems.push(`${name}: ${message.text()}`))
  await page.goto(`http://127.0.0.1:${port}/#as=${name}`)
  return page
}
const picture = (page, name) => (shots ? page.screenshot({ path: `${shots}/${name}.png` }) : undefined)
const until = async (read, wanted, what) => {
  for (let tries = 0; tries < 75; tries += 1) {
    if (wanted(await read())) return
    await new Promise((done) => setTimeout(done, 200))
  }
  assert.fail(`${what}: ${await read()}`)
}
/** On a Mac, the key End only scrolls. */
const END = process.platform === "darwin" ? "Meta+ArrowRight" : "End"
/** How many words are still coming in. */
const arriving = (place) => place.locator("body").evaluate(() => [...CSS.highlights.values()].reduce((sum, one) => sum + one.size, 0))
const button = (page, name) => page.getByRole("button", { name, exact: true })

try {
  const ada = await window("ada")
  const grace = await window("grace", { colorScheme: "dark" })
  for (const page of [ada, grace]) await page.getByRole("button", { name: /Autumn trip/ }).click()
  const text = (page) => () => page.locator(".cm-content").innerText()
  await ada.getByText("We leave on").click()
  await ada.keyboard.press(END)
  await ada.keyboard.type(" Ada writes this.")
  await until(text(grace), (now) => now.includes("Ada writes this."), "Grace sees what Ada writes")
  await grace.getByText("The boat goes only once").click()
  await grace.keyboard.press(END)
  await button(grace, "Bold").click()
  await grace.keyboard.type("Grace too.")
  await until(text(ada), (now) => now.includes("Grace too."), "Ada sees what Grace writes")
  await button(ada, "Let the agent edit").click()
  await ada.keyboard.type(" More, while the agent works.")
  await grace.getByText("Three days at the lake").waitFor()
  await until(() => arriving(grace), (now) => now > 0, "Grace sees the new words come in")
  await until(text(ada), (now) => !now.includes("platform two") && now.includes("five o'clock"), "the agent goes on step by step")
  assert.equal(await grace.locator(".editor-caret-name", { hasText: "Helper · for Ada" }).count(), 1, "the agent is seen where it works")
  await picture(ada, "document")
  await until(text(ada), (now) => now.includes("platform two") && now.includes("while the agent works"), "the agent's change is merged")
  await button(ada, "Let the agent edit").waitFor()
  await until(() => arriving(grace), (now) => now === 0, "the new words look like all others")
  await button(grace, "Versions").click()
  await grace.getByText("Helper, for Ada").waitFor()
  await picture(grace, "versions-dark")
  await button(grace, "Go back").last().click()
  await until(text(ada), (now) => !now.includes("platform two") && !now.includes("Grace too."), "the first version is back")

  for (const page of [ada, grace]) await page.getByRole("button", { name: /The cabin/ }).click()
  const frame = ada.frameLocator(".canvas iframe")
  const other = grace.frameLocator(".canvas iframe")
  await frame.getByRole("heading", { level: 1 }).click()
  await ada.keyboard.press(END)
  await ada.keyboard.type(", again")
  await other.getByText("The cabin by the lake, again").waitFor()
  await ada.getByLabel("Size").fill("60")
  await until(() => other.locator("h1").evaluate((one) => getComputedStyle(one).fontSize), (size) => size === "60px", "Grace sees the new size")
  await until(() => frame.locator("img").evaluate((one) => one.naturalWidth), (width) => width > 0, "the picture is there")
  await picture(ada, "page")
  await button(ada, "Link").click()
  await picture(ada, "link")
  await ada.keyboard.press("Escape")
  await button(ada, "Let the agent edit").click()
  await other.getByText("Three nights by the lake, again").waitFor()
  await until(() => arriving(other), (now) => now > 0, "Grace sees the new words of a page come in")
  await other.getByText("Canoe").waitFor()
  await button(ada, "Let the agent edit").waitFor()
  await until(() => arriving(other), (now) => now === 0, "the new words of a page look like all others")
  await picture(grace, "page-dark")
  await button(ada, "Page").click()
  await frame.getByText("Click here and write.").waitFor()

  const phone = await window("linus", { viewport: { width: 390, height: 780 }, hasTouch: true })
  await phone.getByRole("button", { name: /Notes from Monday/ }).waitFor()
  await picture(phone, "phone-list")
  await phone.getByRole("button", { name: /The cabin/ }).click()
  await phone.frameLocator(".canvas iframe").locator("h1").click()
  await picture(phone, "phone-page")
  await button(phone, "Style").click()
  await picture(phone, "phone-style")

  const app = await window("ada")
  await app.addInitScript(() => {
    globalThis.said = []
    globalThis.webkit = { messageHandlers: { editor: { postMessage: (message) => globalThis.said.push(message) } } }
  })
  const [{ id }] = await (await fetch(`http://127.0.0.1:${port}/api/artifacts`, { headers: { "x-person": "ada" } })).json()
  await app.goto(`http://127.0.0.1:${port}/embed.html?artifact=${id}&as=grace&device=Mac`)
  await app.waitForFunction(() => globalThis.said.some((one) => one.type === "state" && one.connected))
  const types = await app.evaluate(() => [...new Set(globalThis.said.map((one) => one.type))])
  assert(types.includes("ready") && !types.includes("connect"), `the app hears ${types}`)
  assert.deepEqual(problems, [])
  console.info("Everything works.")
} finally {
  await browser.close()
  server.kill("SIGTERM")
}
