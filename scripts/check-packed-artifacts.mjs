// Tries the Common Artifacts packages as others get them: packed, and in an app outside of this repository.
// `--to <folder>` also keeps the packed files there, and `--shots <folder>` pictures. `--typescript <version>` checks with another compiler.
import assert from "node:assert/strict"
import { execFileSync, spawn } from "node:child_process"
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { createRequire } from "node:module"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { parseArgs } from "node:util"

const { values: given } = parseArgs({ options: { to: { type: "string" }, shots: { type: "string" }, typescript: { type: "string" } } })
const root = resolve(import.meta.dirname, "..")
const example = join(root, "packages/common-artifacts-example")
const names = ["sdk", "editor", "editing", "react"]
const app = mkdtempSync(join(tmpdir(), "standalone-"))
const packed = join(app, "packed")
const run = (program, args, cwd = app) => execFileSync(program, args, { cwd, stdio: ["ignore", 2, 2] })
let server
let browser

try {
  mkdirSync(packed)
  for (const name of names) {
    rmSync(join(root, "packages", { sdk: "common-artifacts", editor: "artifact-editor" }[name] ?? `common-artifacts-${name}`, "dist"), { recursive: true, force: true })
    run("pnpm", ["--filter", `@common-artifacts/${name}`, "build"], root)
    run("pnpm", ["--filter", `@common-artifacts/${name}`, "pack", "--pack-destination", packed], root)
  }
  const files = readdirSync(packed)
  assert.equal(files.length, names.length)

  cpSync(join(example, "standalone"), app, { recursive: true })
  const about = JSON.parse(readFileSync(join(app, "package.json"), "utf8"))
  for (const name of names) about.dependencies[`@common-artifacts/${name}`] = `file:./packed/${files.find((file) => file.startsWith(`common-artifacts-${name}-`))}`
  if (given.typescript) about.devDependencies.typescript = given.typescript
  writeFileSync(join(app, "package.json"), JSON.stringify(about, null, 2))
  writeFileSync(join(app, "pnpm-workspace.yaml"), "packages: []\n")
  run("pnpm", ["install", "--ignore-scripts"])
  console.info("Installed.")

  run("pnpm", ["exec", "tsc", "-p", "tsconfig.server.json"])
  run("pnpm", ["exec", "tsc", "-p", "tsconfig.web.json"])
  run("pnpm", ["exec", "vite", "build", "web", "--outDir", "../dist"])
  console.info("The types fit, and it builds.")

  const port = 4874
  server = spawn(process.execPath, ["server.ts"], { cwd: app, env: { ...process.env, PORT: String(port) }, stdio: ["ignore", "pipe", "inherit"] })
  await new Promise((done, fail) => {
    server.stdout.once("data", done)
    server.once("exit", () => fail(new Error("The server ended.")))
  })
  const { chromium } = createRequire(join(example, "package.json"))("playwright")
  browser = await chromium.launch()
  const open = async (query) => {
    const page = await (await browser.newContext()).newPage()
    page.setDefaultTimeout(15_000)
    page.on("pageerror", (error) => assert.fail(error.message))
    await page.goto(`http://127.0.0.1:${port}/?${query}`)
    return page
  }
  const [ada, grace] = await Promise.all([open("as=ada"), open("as=grace&own&dark")])
  const write = async (page, after, words) => {
    await page.getByText(after).click()
    await page.keyboard.press(process.platform === "darwin" ? "Meta+ArrowRight" : "End")
    await page.keyboard.type(words)
  }
  await write(ada, "We leave on", " At four.")
  await grace.getByText("At four.").waitFor()
  await fetch(`http://127.0.0.1:${port}/crash`)
  await write(ada, "We leave on", " Bring a tent.")
  await grace.getByText("At four. Bring a tent.").waitFor()
  await ada.getByRole("button", { name: "Undo", exact: true }).click()
  await grace.getByText("Bring a tent.").waitFor({ state: "detached" })
  const page = await open("kind=html")
  await page.frameLocator("iframe").getByText("We leave on Friday.").click()
  await page.getByLabel("Size").fill("40")
  await (await open("kind=html&own")).frameLocator("iframe").locator("p[style*='40px']").waitFor()
  if (given.shots) {
    for (const [name, query, width] of [["page", "kind=html", 1280], ["page-dark", "kind=html&dark", 1280], ["document-dark", "dark", 1280], ["document", "", 1280], ["small", "kind=html", 390]]) {
      const shown = await open(query)
      await shown.setViewportSize({ width, height: 800 })
      const place = query.includes("html") ? shown.frameLocator("iframe").locator("body") : shown.locator(".cm-content")
      await place.getByText("We leave on").click()
      await shown.screenshot({ path: join(given.shots, `${name}.png`) })
    }
  }
  console.info("Two people edit together, also after a crash of the server.")

  if (given.to) {
    mkdirSync(given.to, { recursive: true })
    for (const file of files) copyFileSync(join(packed, file), join(given.to, file))
  }
} finally {
  await browser?.close()
  server?.kill()
  rmSync(app, { recursive: true, force: true })
}
