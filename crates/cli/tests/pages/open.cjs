// Opens a page as an app does, and prints what its scripts found. `node open.cjs <address> <framed|alone|bare>`
const { createServer } = require("node:http")
const { chromium } = require("playwright")

const [address, how] = process.argv.slice(2)

async function main() {
  const app = createServer((_, response) => {
    response.writeHead(200, { "content-type": "text/html", "set-cookie": "token=secret" })
    response.end(`<title>app</title><script>localStorage.token = "secret"</script><iframe src="${address}"></iframe>`)
  })
  await new Promise((resolve) => app.listen(0, "127.0.0.1", resolve))
  const browser = await chromium.launch()
  const context = await browser.newContext()
  const page = await context.newPage()
  const said = new Promise((resolve) => {
    page.on("console", (message) => message.text().startsWith("found ") && resolve(message.text().slice(6)))
  })
  if (how === "alone") {
    // As if an app was served by the hub itself.
    await page.goto(new URL("/v1/health", address).href)
    await page.evaluate(() => void ((localStorage.token = "secret"), (document.cookie = "token=secret")))
  }
  const start = how === "framed" ? `http://127.0.0.1:${app.address().port}/` : address
  await page.goto(start)
  const found = await said
  await page.waitForTimeout(3000)
  const stayed = page.url() === start && context.pages().length === 1
  process.stdout.write(JSON.stringify({ found: JSON.parse(found), stayed }))
  await browser.close()
  app.close()
}

void main()
