import { createServer, type Server } from "node:http"
import type { AddressInfo } from "node:net"
import { fileURLToPath } from "node:url"
import { chromium, type Browser, type FrameLocator, type Page } from "playwright"
import { afterAll, beforeAll, expect, test } from "vitest"
import { createServer as createPages, type ViteDevServer } from "vite"

/** On a Mac, the key End only scrolls. */
const END = process.platform === "darwin" ? "Meta+ArrowRight" : "End"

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
  one: FrameLocator
  other: FrameLocator
  text: () => Promise<string>
  errors: string[]
}

const PAGE = `<!DOCTYPE html>
<html lang=en>
<head><title>Trip</title><style>p { margin: 20px 0 } section { padding: 30px; background: #eee }</style></head>
<body CLASS='a'>
  <h1 id=top>Spring &amp; <em>summer</EM></h1>
  <section>
    <p>One &lt;two&gt;
       three</p>
    <p class=x>Four <b>five</b> six</p>
  </section>
  <ul><li>Tent<li>Map</ul>
  <img src="data:image/gif;base64,R0lGODlhAQABAAAAACwAAAAAAQABAAA=" width=80 height=60 alt=''>
  <p>The end.</p>
</body>
</html>
`

async function open(text = PAGE, size = { width: 1400, height: 1000 }): Promise<Window> {
  const context = await browser.newContext({ viewport: size })
  const page = await context.newPage()
  const errors: string[] = []
  page.on("dialog", () => void errors.push("dialog"))
  page.on("pageerror", (error) => void errors.push(String(error)))
  await page.goto(new URL("test.html", pages.resolvedUrls?.local[0]).href)
  await page.waitForFunction(() => typeof window.begin === "function")
  await page.evaluate((text) => window.begin(text, "html"), text)
  const frames = page.locator("iframe.editor-page")
  await frames.nth(1).waitFor()
  const [one, other] = [frames.nth(0).contentFrame(), frames.nth(1).contentFrame()]
  await expect.poll(() => other.locator("body").evaluate((body) => body.childElementCount)).toBeGreaterThan(0)
  return { page, one, other, text: () => page.evaluate(() => window.hub.text), errors }
}

const press = async (page: Page, ...keys: string[]) => {
  for (const key of keys) await page.keyboard.press(key)
}

const button = ({ page }: Window, name: string) => page.getByRole("button", { name, exact: true }).first()

/** Puts the cursor behind these words, which are the last ones of a block. */
async function clickEnd({ page, one }: Window, words: string): Promise<void> {
  await one.getByText(words).first().click()
  await press(page, END)
}

test("only what was typed is different in the file", async () => {
  const both = await open()
  const { page, one, other, text, errors } = both
  expect(await text()).toBe(PAGE)
  await clickEnd(both, "The end.")
  await page.keyboard.type(" Or <b> & not")
  const end = PAGE.replace("The end.", "The end. Or &lt;b> &amp; not")
  await expect.poll(text).toBe(end)
  await expect.poll(() => other.locator("p").last().textContent()).toBe("The end. Or <b> & not")
  await one.getByText("three").click()
  await press(page, END)
  await page.keyboard.type("!")
  await press(page, "Home", "Delete")
  await expect.poll(text).toBe(end.replace("One &lt;", "ne &lt;").replace("three", "three!"))
  await one.getByText("five").dblclick()
  await page.keyboard.type("5")
  await expect.poll(text).toContain("Four <b>5</b> six")
  await press(page, "Backspace")
  expect(errors).toEqual([])
})

test("a new line, and two lines that become one", async () => {
  const both = await open()
  const { page, one, text } = both
  await one.getByText("five").click()
  await press(page, END, ...Array<string>(5).fill("ArrowLeft"))
  await press(page, "Enter")
  await page.keyboard.type("x")
  await expect.poll(text).toBe(PAGE.replace("Four <b>five</b> six</p>", "Four <b>fiv</b></p>\n    <p class=x><b>xe</b> six</p>"))
  await press(page, "Backspace", "Backspace")
  await expect.poll(text).toBe(PAGE.replace("<b>five</b>", "<b>fiv</b><b>e</b>"))
  await clickEnd(both, "Spring")
  await press(page, "Enter")
  await page.keyboard.type("Hi")
  await expect.poll(text).toContain("<em>summer</EM></h1>\n  <p>Hi</p>\n  <section>")
  await clickEnd(both, "Tent")
  await press(page, "Shift+Enter")
  await page.keyboard.type("big")
  await press(page, "Enter")
  await page.keyboard.type("Rope")
  await expect.poll(text).toContain("<ul><li>Tent<br>big<li>Rope</li><li>Map</ul>")
})

test("marks and links are around the words that were selected", async () => {
  const both = await open()
  const { page, one, text } = both
  await one.getByText("Four").click()
  await press(page, "Home", "Shift+End", "ControlOrMeta+b")
  await expect.poll(text).toContain("<p class=x><strong>Four </strong><b>five</b><strong> six</strong></p>")
  await press(page, "ControlOrMeta+b")
  await expect.poll(text).toContain("<p class=x>Four five six</p>")
  await one.getByText("The end.").dblclick({ position: { x: 5, y: 8 } })
  page.once("dialog", (dialog) => void dialog.accept("https://example.com/?a=1&b"))
  await button(both, "Link").click()
  await expect.poll(text).toContain('<p><a href="https://example.com/?a=1&amp;b">The</a> end.</p>')
  await clickEnd(both, " end.")
  await press(page, "ControlOrMeta+i")
  await page.keyboard.type("so")
  await press(page, "ControlOrMeta+i")
  await page.keyboard.type(" on")
  await expect.poll(text).toContain("end.<em>so</em> on</p>")
})

test("colours and spacing are styles of the block", async () => {
  const both = await open()
  const { page, one, other, text } = both
  await one.getByText("The end.").click()
  const style = page.getByRole("group", { name: "Style" }).first()
  await style.getByLabel("Text").fill("#ff0000")
  await style.getByLabel("Inside").fill("12")
  await press(page, "Tab")
  const styles = "color: #ff0000; padding-top: 12px; padding-right: 12px; padding-bottom: 12px; padding-left: 12px"
  const sorted = (source: string) => source.replace(/style="([^"]*)"/, (_all, one: string) => one.split("; ").sort().join("; "))
  await expect.poll(async () => sorted(await text())).toBe(PAGE.replace("<p>The", `<p ${styles.split("; ").sort().join("; ")}>The`))
  await expect.poll(() => other.getByText("The end.").evaluate((one) => getComputedStyle(one).color)).toBe("rgb(255, 0, 0)")
})

/** Takes the handle of the selected block to a place in the page of the first window. */
async function drag({ page }: Window, name: string, to: { x: number; y: number }, isDone = true): Promise<void> {
  await expect.poll(() => page.locator(".editor-handle").first().textContent()).toBe(name)
  const handle = (await page.locator(".editor-handle").first().boundingBox())!
  const frame = (await page.locator("iframe.editor-page").first().boundingBox())!
  await page.mouse.move(handle.x + 8, handle.y + 8)
  await page.mouse.down()
  await page.mouse.move(frame.x + to.x, frame.y + to.y - 20, { steps: 4 })
  await page.mouse.move(frame.x + to.x, frame.y + to.y, { steps: 4 })
  if (isDone) await page.mouse.up()
}

const boxOf = (frame: FrameLocator, words: string) => frame.getByText(words).first().evaluate((one) => one.getBoundingClientRect().toJSON() as DOMRect)

test("blocks are moved by dragging, while somebody else writes in them", async () => {
  const both = await open()
  const { page, one, other, text } = both
  await one.getByText("The end.").click()
  const first = await boxOf(one, "One")
  await drag(both, "p", { x: first.x + 20, y: first.y + first.height - 4 })
  const moved = PAGE.replace("\n  <p>The end.</p>", "").replace("three</p>", "three</p>\n  <p>The end.</p>")
  await expect.poll(text).toBe(moved)
  await expect.poll(() => other.locator("section p").count()).toBe(3)
  // The cursor is still in it.
  await press(page, END)
  await page.keyboard.type(" Now.")
  await expect.poll(text).toBe(moved.replace("The end.", "The end. Now."))
  // An item only fits into a list.
  await one.getByText("Map").click()
  await drag(both, "li", { x: first.x + 20, y: first.y + 4 })
  expect(await text()).toBe(moved.replace("The end.", "The end. Now."))
  const tent = await boxOf(one, "Tent")
  await drag(both, "li", { x: tent.x + 20, y: tent.y + 2 })
  await expect.poll(text).toContain("<ul><li>Map<li>Tent</ul>")
  await press(page, "ControlOrMeta+z")
  await expect.poll(text).toContain("<ul><li>Tent<li>Map</ul>")
  // Escape ends it without a change.
  await one.getByText("Spring").click()
  const before = await text()
  await drag(both, "h1", { x: first.x + 20, y: first.y + 4 }, false)
  await press(page, "Escape")
  await page.mouse.up()
  expect(await text()).toBe(before)
})

test("everything also goes with the keyboard", async () => {
  const both = await open()
  const { page, one, text } = both
  await one.getByText("The end.").click()
  await press(page, "Alt+ArrowUp")
  await expect.poll(text).toMatch(/<\/ul>\n {2}<p>The end\.<\/p>\n {2}<img/)
  await press(page, "Escape")
  expect(await page.evaluate(() => document.activeElement?.getAttribute("aria-label"))).toContain("Move p.")
  await press(page, "ArrowUp", "ArrowUp")
  await expect.poll(text).toMatch(/<\/h1>\n {2}<p>The end\.<\/p>\n {2}<section>/)
  await press(page, "Delete")
  await expect.poll(text).toBe(PAGE.replace("\n  <p>The end.</p>", ""))
  await press(page, "ControlOrMeta+z")
})

test("pictures are selected, replaced and described", async () => {
  const both = await open()
  const { page, one, other, text } = both
  await one.locator("img").click()
  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64")
  const chosen = page.waitForEvent("filechooser")
  await button(both, "Picture").click()
  await (await chosen).setFiles({ name: "a.png", mimeType: "image/png", buffer: png })
  await expect.poll(text).toContain(`<img src="data:image/png;base64,${png.toString("base64")}" width=80 height=60 alt="">`)
  await expect.poll(() => other.locator("img").getAttribute("src")).toContain("data:image/png")
  await one.getByText("One").click()
  const again = page.waitForEvent("filechooser")
  await button(both, "Picture").click()
  await (await again).setFiles({ name: "a.png", mimeType: "image/png", buffer: png })
  await expect.poll(() => other.locator("section img").count()).toBe(1)
  await button(both, "Remove").click()
  await expect.poll(() => other.locator("section img").count()).toBe(0)
})

test("undo only takes back what one did, also a removed block", async () => {
  const both = await open()
  const { page, one, other, text } = both
  await one.getByText("One").click()
  await button(both, "Select what is around it").click()
  await button(both, "Remove").click()
  await expect.poll(() => other.locator("section").count()).toBe(0)
  await other.getByText("The end.").click()
  await press(page, END)
  await page.keyboard.type(" Yes.")
  await button(both, "Undo").click()
  await expect.poll(text).toBe(PAGE.replace("The end.", "The end. Yes."))
  await expect.poll(() => one.locator("section p").count()).toBe(2)
})

test("words of an input method come in, while somebody else writes in the same paragraph", async () => {
  const both = await open()
  const { page, one, other, text } = both
  await clickEnd(both, "The end.")
  const input = await page.context().newCDPSession(page)
  const compose = (word: string) => input.send("Input.imeSetComposition", { text: word, selectionStart: word.length, selectionEnd: word.length })
  await compose("k")
  await compose("\u304b")
  await page.evaluate(() =>
    window.hub.agentWorks(0, (doc) => {
      const node = doc.getTree("page").roots().at(-1)!
      ;(node.data.get("t") as unknown as { insert: (at: number, text: string) => void }).insert(0, "So: ")
    }, () => undefined),
  )
  await expect.poll(() => other.locator("p").last().textContent()).toContain("So: ")
  await compose("\u304b\u3093")
  await input.send("Input.insertText", { text: "\u6f22" })
  await expect.poll(text).toBe(PAGE.replace("The end.", "So: The end.\u6f22"))
  await expect.poll(() => one.locator("p").last().textContent()).toBe("So: The end.\u6f22")
})

/** What a stranger could put into a page. `url` must never be asked for anything. */
const evil = (url: string) => `
<script>parent.postMessage("x", "*"); fetch("${url}/script"); alert(1)</script>
<img src="${url}/img" onerror="alert(2)" srcset="${url}/srcset 2x"><img src=x onerror=alert(3)>
<p onclick="alert(4)" onfocus=alert(5) style="background: url(${url}/style)">click me</p>
<p><a href="javascript:alert(6)" ping="${url}/ping" target=_top>bad link</a> <a href="${url}/link">link</a></p>
<svg onload="alert(7)"><script>alert(8)</script><image href="${url}/svgimage"/><use href="${url}/use#a"/><a href="javascript:alert(9)"><text y=20>drawn</text></a><set attributeName=href to="javascript:alert(1)"/><foreignObject><iframe src="${url}/foreign"></iframe></foreignObject></svg>
<iframe src="${url}/iframe" srcdoc="<script>alert(10)</script>"></iframe><object data="${url}/object"></object><embed src="${url}/embed">
<video src="${url}/video" poster="${url}/poster" autoplay></video><audio src="${url}/audio" autoplay></audio>
<form action="${url}/form" name=body><input name=createElement autofocus onfocus=alert(11)><button formaction="javascript:alert(12)">send</button></form>
<img name=getSelection><img name=defaultView id=documentElement>
<style>@import "${url}/import"; @font-face { font-family: a; src: url(${url}/font) } h6 { font-family: a; background: url(${url}/css) } </style>
<link rel=stylesheet href="${url}/link-css"><meta http-equiv=refresh content="0; url=${url}/refresh"><base href="${url}/">
<h6>styled</h6><details ontoggle=alert(13) open><summary>x</summary>y</details><marquee onstart=alert(14)>m</marquee>
<math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;img src=1 onerror=alert(15)&gt;"></table></mtext></math>
<noscript><p title="</noscript><img src=x onerror=alert(16)>"></noscript><template><img src=x onerror=alert(17)></template>
<custom-element onclick=alert(18) is=x>own</custom-element>`

async function pasteHtml({ page }: Window, html: string): Promise<void> {
  await page.locator("iframe.editor-page").first().evaluate((frame, html) => {
    const inner = (frame as HTMLIFrameElement).contentDocument!
    const data = new DataTransfer()
    data.setData("text/html", html)
    data.setData("text/plain", "plain")
    inner.activeElement?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }))
  }, html)
}

const RUNS = "script, iframe, object, embed, link, base, meta[http-equiv=refresh], noscript, template, form[name], [srcdoc], [ping], [autofocus]"

test("a hostile page runs nothing, reaches nothing and asks nobody", async () => {
  asked.length = 0
  const url = `http://127.0.0.1:${(outside.address() as AddressInfo).port}`
  const head = `<html onclick=alert(20)><head><script>alert(21)</script><meta http-equiv=refresh content="0; url=${url}/head"><link rel=stylesheet href="${url}/head-css"><style>@import url(${url}/head-import);</style></head><body onload=alert(22) background="${url}/body">`
  const both = await open(`${head}<p>start</p>${evil(url)}<p>end</p></body></html>`)
  const { page, one, other, text, errors } = both
  const before = await text()
  for (const words of ["click me", "bad link", "link", "styled", "send", "own"]) await one.getByText(words, { exact: true }).first().click({ force: true })
  await one.getByText("bad link").click({ modifiers: ["ControlOrMeta"] })
  await one.getByText("start").click()
  await pasteHtml(both, `<b>bold</b> ${evil(url)}`)
  await expect.poll(text).toContain("<strong>bold</strong>")
  const pasted = (await text()).slice((await text()).indexOf("<p>start"), (await text()).indexOf("<script>parent"))
  expect(pasted).not.toMatch(/onclick|onerror|javascript|<img|<svg|<script|<style|<form|127\.0\.0\.1:\d+\/(?!link")/)
  // Another editor doesn't keep to the rules, as far as the hub lets it.
  await page.evaluate((source) => {
    const data = window.hub
    data.agentWorks(0, (doc) => {
      const tree = doc.getTree("page")
      const add = (values: Record<string, string>) => {
        const node = tree.createNode()
        for (const [key, value] of Object.entries(values)) node.data.set(key, value)
      }
      add({ x: source })
      add({ o: "<script>", c: "</script>" })
      add({ o: "<iframe src='javascript:parent.alert(30)'>", c: "</iframe>" })
      add({ o: "<h5 onclick=alert(31)>", "a:href": "javascript:alert(32)", "s:background-image": `url(http://127.0.0.1:1/x)`, "a:onfocus": "alert(33)" })
      add({ o: "<img>", "a:src": "javascript:alert(34)", "a:onerror": "alert(35)" })
    }, () => undefined)
  }, evil(url))
  await expect.poll(() => other.locator("h6").count()).toBe(2)
  await other.locator("h6").last().click({ force: true })
  await page.waitForTimeout(500)
  expect({ asked, errors: errors.filter((one) => one === "dialog"), followed: await page.evaluate(() => window.followed) }).toEqual({
    asked: [],
    errors: [],
    followed: [],
  })
  for (const frame of [one, other]) {
    expect(await frame.locator(RUNS).count()).toBe(0)
    const active = await frame.locator("html").evaluate((html) =>
      [html, ...Array.from(html.querySelectorAll("*"))].flatMap((element) =>
        Array.from(element.attributes).filter(({ name, value }) => name.startsWith("on") || /javascript:/i.test(value)).map(({ name }) => `${element.localName} ${name}`),
      ),
    )
    expect(active).toEqual([])
  }
  // The editor still works, and what it didn't show is still in the file.
  expect((await text()).includes(before.slice(before.indexOf("<script>parent"), before.indexOf("<p>end")))).toBe(true)
  expect(await page.evaluate(() => Object.keys(window).includes("evil"))).toBe(false)
})

test("even with scripts allowed for the frame, the page's own rules stop them", async () => {
  const both = await open("<p>x</p>")
  const answers = await both.page.evaluate(async () => {
    const frame = document.querySelector<HTMLIFrameElement>("iframe.editor-page")!
    const again = document.createElement("iframe")
    again.setAttribute("sandbox", "allow-same-origin allow-scripts")
    again.srcdoc = frame.srcdoc
    await new Promise((done) => {
      again.onload = done
      document.body.append(again)
    })
    const page = again.contentDocument!
    const mark = (window as unknown as { ran: string[] }).ran = []
    const script = page.createElement("script")
    script.textContent = "parent.ran.push('inline')"
    const button = page.createElement("button")
    button.setAttribute("onclick", "parent.ran.push('handler')")
    const link = page.createElement("a")
    link.href = "javascript:parent.ran.push('link')"
    page.body.append(script, button, link)
    button.click()
    link.click()
    await new Promise((done) => setTimeout(done, 200))
    return mark
  })
  expect(answers).toEqual([])
})

test("the cursors of others are where they write, and the app hears what the page is", async () => {
  const both = await open(`${PAGE}<script>1</script>`)
  const { page, one, other } = both
  await expect.poll(() => page.locator(".notice").first().textContent()).toContain("scripts of this page are off")
  await other.getByText("The end.").click()
  await expect.poll(() => page.locator(".pane").first().locator(".editor-person-name").textContent()).toContain("Grace")
  const [caret, words] = [await page.locator(".pane").first().locator(".editor-person-caret").boundingBox(), await one.getByText("The end.").boundingBox()]
  expect(Math.abs(caret!.y - words!.y)).toBeLessThan(12)
  const made = await open("<html><head><script src=app.js></script><link rel=stylesheet href=style.css></head><body><div id=root></div><script>x()</script></body></html>")
  await expect.poll(() => made.page.locator(".notice").first().textContent()).toContain("Scripts make this page")
  expect(await made.page.evaluate(() => window.loads)).toEqual(["style.css", "style.css"])
})

test("a page with 5,000 elements stays fast", async () => {
  const cards = Array.from({ length: 1250 }, (_, at) => `<section class=card><h3>Card ${at}</h3><p>Some words for <b>number</b> ${at}.</p><ul><li>One<li>Two</ul></section>`)
  const begun = performance.now()
  const both = await open(`<!DOCTYPE html><body>\n${cards.join("\n")}\n</body>`)
  const opened = performance.now() - begun
  const { page, one, text } = both
  await one.getByText("Some words for").first().click()
  await press(page, END)
  const times = await page.evaluate(async () => {
    const frames = Array.from(document.querySelectorAll<HTMLIFrameElement>("iframe.editor-page"), (frame) => frame.contentDocument!)
    const times: number[] = []
    for (let round = 0; round < 30; round += 1) {
      const begun = performance.now()
      const seen = new Promise((done) => {
        const look = new MutationObserver(() => {
          if (!frames[1]!.body.textContent!.includes(`w${round}x`)) return
          look.disconnect()
          done(null)
        })
        look.observe(frames[1]!.body, { childList: true, subtree: true, characterData: true })
      })
      frames[0]!.execCommand("insertText", false, `w${round}x`)
      await seen
      times.push(performance.now() - begun)
    }
    return times.sort((a, b) => a - b)
  })
  const size = await page.evaluate(() => window.hub.size)
  console.info(`5,000 elements: open twice in ${opened.toFixed(0)} ms, ${times[15]?.toFixed(0)} ms to the other window and ${times[28]?.toFixed(0)} ms at the slow end, ${(size / 1000).toFixed(0)} KB`)
  expect(times[15]).toBeLessThan(200)
  expect(await text()).toContain("w29x")
})
