// Opens a page as an app does, and prints what its scripts found. `node open.cjs <address> <framed|alone|bare|app>`
const { createServer } = require("node:http")
const { chromium } = require("playwright")

const [address, how] = process.argv.slice(2)

// Answers for the hub, as an app with a web view of its own does. Everything else goes to the network.
async function answerAsApp(context) {
  const get = (path) => fetch(new URL(path, address), { headers: { authorization: `Bearer ${process.env.TOKEN}` } })
  const shown = await (await get(address)).json()
  const files = new Map()
  for (const file of shown.files) files.set(file.path, { file, body: await (await get(`/v1/files/${file.hash}`)).arrayBuffer() })
  await context.route("**/*", (route) => {
    const url = route.request().url()
    if (url === shown.address) {
      return route.fulfill({ body: shown.html, contentType: "text/html; charset=utf-8", headers: shown.headers })
    }
    if (!url.startsWith(shown.address)) return route.continue()
    const found = url.startsWith(shown.folder) && files.get(decodeURIComponent(url.slice(shown.folder.length)))
    if (!found) return route.fulfill({ status: 404 })
    const headers = { ...shown.file_headers, "content-type": found.file.content_type }
    return route.fulfill({ body: Buffer.from(found.body), headers })
  })
  return shown.address
}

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
  const start =
    how === "framed" ? `http://127.0.0.1:${app.address().port}/` : how === "app" ? await answerAsApp(context) : address
  await page.goto(start)
  const found = await said
  await page.waitForTimeout(3000)
  const stayed = page.url() === start && context.pages().length === 1
  process.stdout.write(JSON.stringify({ found: JSON.parse(found), stayed }))
  await browser.close()
  app.close()
}

void main()
