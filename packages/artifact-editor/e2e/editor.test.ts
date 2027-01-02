import { createServer, type Server } from "node:http"
import type { AddressInfo } from "node:net"
import { fileURLToPath } from "node:url"
import { chromium, type Browser, type Locator, type Page } from "playwright"
import { afterAll, beforeAll, expect, test } from "vitest"
import { createServer as createPages, type ViteDevServer } from "vite"

let browser: Browser
let pages: ViteDevServer
let outside: Server
/** What came to a server that nobody should ever ask. */
const asked: string[] = []

beforeAll(async () => {
  outside = createServer((request, response) => {
    asked.push(request.url ?? "")
    response.end()
  })
  await new Promise<void>((done) => outside.listen(0, "127.0.0.1", done))
  const configFile = fileURLToPath(new URL("../pages/vite.config.ts", import.meta.url))
  pages = await createPages({ configFile, logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false } })
  await pages.listen()
  browser = await chromium.launch()
})

afterAll(async () => {
  await browser.close()
  await pages.close()
  outside.close()
})

interface Window {
  page: Page
  one: Locator
  other: Locator
  text: () => Promise<string>
}

async function open(text: string): Promise<Window> {
  const context = await browser.newContext({ permissions: ["clipboard-read", "clipboard-write"] })
  const page = await context.newPage()
  page.on("dialog", () => void (alerts += 1))
  await page.goto(new URL("test.html", pages.resolvedUrls?.local[0]).href)
  await page.waitForFunction(() => typeof window.begin === "function")
  await page.evaluate((text) => window.begin(text), text)
  const content = page.locator(".cm-content")
  await content.nth(1).waitFor()
  return { page, one: content.nth(0), other: content.nth(1), text: () => page.evaluate(() => window.hub.text) }
}

let alerts = 0

const press = async (page: Page, ...keys: string[]) => {
  for (const key of keys) await page.keyboard.press(key)
}

async function pasteHtml(page: Page, html: string, plain: string): Promise<void> {
  await page.evaluate(
    ([html, plain]) => {
      const data = new DataTransfer()
      data.setData("text/html", html)
      data.setData("text/plain", plain)
      document.activeElement?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }))
    },
    [html, plain] as const,
  )
}

test("a button works before anybody has clicked", async () => {
  const { page, text } = await open("# Plan\n\nMonday.\n")
  await page.getByRole("button", { name: "Bold" }).first().click()
  await expect.poll(text).toBe("# **Plan**\n\nMonday.\n")
})

test("what one types is in the other, and undo takes back only what one did", async () => {
  const { page, one, other, text } = await open("# Plan\n\nMonday.\n")
  await one.getByText("Monday.").click()
  await press(page, "End")
  await page.keyboard.type(" Really.")
  await expect.poll(() => other.innerText()).toContain("Monday. Really.")
  await other.getByText("Plan").click()
  await press(page, "End")
  await page.keyboard.type(" B")
  await expect.poll(text).toBe("# Plan B\n\nMonday. Really.\n")
  await one.getByText("Monday.").click()
  await press(page, "ControlOrMeta+z")
  await expect.poll(text).toBe("# Plan B\n\nMonday.\n")
  await press(page, "ControlOrMeta+z")
  expect(await text()).toBe("# Plan B\n\nMonday.\n")
  await press(page, "ControlOrMeta+Shift+Z")
  await expect.poll(text).toBe("# Plan B\n\nMonday. Really.\n")
  expect(await page.locator(".editor-caret-name").allTextContents()).toEqual(["Grace \u00b7 test", "Ada \u00b7 test"])
})

test("a file keeps its line breaks, and everything that nobody touched", async () => {
  const source = "\ufeffTitle\r\n=====\r\n\r\n* a\r\n*   b  \r\n\r\n\r\n<b>x</b>\tend\r\n"
  const { page, one, text } = await open(source)
  expect(await text()).toBe(source)
  await one.getByText("Title").click()
  await press(page, "End", "Enter")
  await page.keyboard.type("New")
  await expect.poll(text).toBe(source.replace("Title\r\n", "Title\r\nNew\r\n"))
  await press(page, "Home", "Backspace")
  await expect.poll(text).toBe(source.replace("Title\r\n", "TitleNew\r\n"))
})

test("lists go on, and tasks can be ticked", async () => {
  const { page, one, text } = await open("- [ ] one\n")
  await one.getByText("one").click()
  await press(page, "End", "Enter")
  await page.keyboard.type("two")
  await expect.poll(text).toBe("- [ ] one\n- [ ] two\n")
  await one.getByRole("checkbox").first().click()
  await expect.poll(text).toBe("- [x] one\n- [ ] two\n")
})

test("words of an input method come in as one piece", async () => {
  const { page, one, other, text } = await open("**bold** ")
  await one.click()
  await press(page, "Control+End")
  const input = await page.context().newCDPSession(page)
  for (const part of ["k", "ka", "\u304b", "\u304b\u3093"]) {
    await input.send("Input.imeSetComposition", { text: part, selectionStart: part.length, selectionEnd: part.length })
  }
  await input.send("Input.insertText", { text: "\u6f22" })
  await expect.poll(text).toBe("**bold** \u6f22")
  await expect.poll(() => other.innerText()).toContain("\u6f22")
})

test("formatted text is pasted as Markdown", async () => {
  const { page, one, text } = await open("")
  await one.click()
  const list = "<ol><li>one<ul><li>inner</li></ul></li><li>two</li></ol>"
  const html = `<style>p{}</style><h2>Title</h2><p>a <b>bold</b> and <a href="https://a.b/c">link</a> 2*3</p>${list}`
  await pasteHtml(page, html, "plain")
  await expect.poll(text).toBe("## Title\n\na **bold** and [link](https://a.b/c) 2\\*3\n\n1. one\n   - inner\n2. two")
  await press(page, "ControlOrMeta+a")
  await pasteHtml(page, '<span style="color:red">let a = b * c</span>', "let a = b * c")
  await expect.poll(text).toBe("let a = b * c")
})

test("nothing in a document or in what somebody pastes runs, or asks a server", async () => {
  const { port } = outside.address() as AddressInfo
  const url = `http://127.0.0.1:${port}`
  const evil = [
    `<script>alert(1)</script><img src="${url}/a" onerror="alert(1)">`,
    `![picture](${url}/b) [click me](javascript:alert(1)) <${url}/c>`,
    `<iframe src="${url}/d"></iframe><svg onload="alert(1)"><image href="${url}/e"/></svg>`,
    `<style>@import "${url}/f"; * { background: url(${url}/g) }</style>`,
    `<link rel="prefetch" href="${url}/h"><meta http-equiv="refresh" content="0;url=${url}/i">`,
    `[link]: ${url}/j "title"`,
  ]
  const { page, one, other } = await open(`start\n\n${evil.join("\n\n")}\n\nend\n`)
  await one.getByText("start").click()
  await pasteHtml(page, `<h1>x</h1>${evil.join("")}<a href="javascript:alert(1)">bad</a>`, "x")
  await one.getByText("click me", { exact: true }).click({ modifiers: ["ControlOrMeta"] })
  await page.evaluate((text) => window.hub.agentWorks(0, (doc) => doc.getText("text").insert(0, text), () => undefined), evil.join("\n\n"))
  await expect.poll(async () => (await other.innerText()).split("<script>").length).toBeGreaterThan(2)
  await page.waitForTimeout(300)
  expect({ asked, alerts, followed: await page.evaluate(() => window.followed) }).toEqual({ asked: [], alerts: 0, followed: [] })
  const made = await page.locator(".cm-content").locator("script, img:not(.cm-widgetBuffer), iframe, svg, style, link, a, meta, object").count()
  expect(made).toBe(0)
})

test("a name can't be HTML, and a broken cursor harms nobody", async () => {
  const { page, one, text } = await open("text")
  await page.evaluate(() => {
    const person = (editor: string, name: string, cursor: string) => ({ editor, by: { person: { name } }, device: "x", cursor })
    const people = [person("7", "<img src=x onerror=alert(1)>", "AAAA.AAAA"), person("nobody", "B", "%%%"), person("9", "C", ".")]
    window.hub.tell({ type: "people", people })
  })
  await expect.poll(() => page.locator(".person").first().textContent()).toContain("<img")
  await one.click()
  await page.keyboard.type("still ")
  await expect.poll(text).toContain("still ")
  expect(alerts).toBe(0)
})

test("a screen reader finds a text field with a name, and what is ticked", async () => {
  const { page } = await open("# Title\n\n- [x] done\n")
  await page.getByRole("textbox", { name: "Document" }).first().waitFor()
  expect(await page.getByRole("checkbox", { name: "Done", checked: true }).count()).toBe(2)
  expect(await page.getByRole("button", { name: "Bold" }).count()).toBe(2)
})

test.each(["\n", "\r\n"])("random typing in both ends with the same in both and in the hub, with %j", async (lineBreak) => {
  const lines = ["# Title", "", "- [ ] one", "- two", "", "> quote", "", "1. a", "2. **b** [c](d)", "", "```", "code", "```", ""]
  const { page, one, other, text } = await open(lines.join(lineBreak))
  const keys = ["a", "Enter", "Enter", "Backspace", "Delete", "ArrowUp", "ArrowDown", "ArrowLeft", "End", "Home", "Space", "*", "Tab"]
  const more = ["Shift+ArrowUp", "ControlOrMeta+Home", "ControlOrMeta+End", "ControlOrMeta+b", "ControlOrMeta+z", "ControlOrMeta+Shift+Z"]
  // The same each time, so that a failure can be looked at.
  let seed = 7
  const next = (most: number) => (seed = (seed * 48271) % 2147483647) % most
  for (let round = 0; round < 20; round += 1) {
    await (next(2) === 0 ? one : other).focus()
    for (let count = 0; count < 8; count += 1) await press(page, [...keys, ...more][next(keys.length + more.length)] ?? "a")
  }
  await page.waitForTimeout(300)
  const all = await text()
  expect(await page.evaluate(() => window.shown())).toEqual([all.replaceAll("\r\n", "\n"), all.replaceAll("\r\n", "\n")])
  expect(all.replaceAll(lineBreak, "")).not.toMatch(/[\r\n]/)
})
