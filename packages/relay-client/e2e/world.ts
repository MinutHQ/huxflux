import { execFile, spawn, type ChildProcess } from "node:child_process"
import { createServer, type Server } from "node:http"
import { mkdtemp, readFile, rm } from "node:fs/promises"
import type { AddressInfo } from "node:net"
import { tmpdir } from "node:os"
import { extname, join } from "node:path"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"
import { promisify } from "node:util"
import { chromium, type Browser, type Page, type WebSocket } from "playwright"
import { build } from "vite"

const run = promisify(execFile)
const programs = process.env.HUXFLUX_PROGRAMS ?? fileURLToPath(new URL("../../../target/debug", import.meta.url))
const dist = fileURLToPath(new URL("./dist", import.meta.url))
const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" }

/** A real hub, a real relay and a real browser. */
export class World {
  readonly #processes: ChildProcess[] = []
  #relay: ChildProcess | undefined
  /** Everything that passed the relay, as it saw it. */
  readonly seen: Buffer[] = []
  /** Every connection that a page opened. */
  readonly sockets: WebSocket[] = []

  private constructor(
    readonly home: string,
    readonly pages: Server,
    readonly browser: Browser,
    readonly relayPort: number,
    public hubUrl = "",
    public token = "",
  ) {}

  static async start(): Promise<World> {
    const page = fileURLToPath(new URL("./page", import.meta.url))
    await build({ root: page, logLevel: "error", build: { outDir: dist, emptyOutDir: true, target: "es2022" } })
    const home = await mkdtemp(join(tmpdir(), "huxflux-browser-"))
    const pages = createServer((request, response) => void servePage(request.url ?? "/", response))
    await listen(pages)
    const browser = await chromium.launch()
    const world = new World(home, pages, browser, await freePort())
    try {
      await world.#connect()
      return world
    } catch (error) {
      await world.stop()
      throw error
    }
  }

  async #connect(): Promise<void> {
    await this.startRelay()
    const hub = this.#start("huxflux", ["--home", this.home, "--listen", "127.0.0.1:0", "hub"])
    for await (const line of createInterface({ input: hub.stdout! })) {
      this.hubUrl = line
      break
    }
    await this.huxflux("remote", this.relayUrl)
    const code = await this.huxflux("pair", "client")
    this.token = (await this.addClient("test", code)).token
    await until(async () => ((await this.direct("/v1/remote")) as { data: { state: string } }).data.state === "connected")
  }

  get relayUrl(): string {
    return `http://127.0.0.1:${this.relayPort}`
  }

  get pageUrl(): string {
    return `http://127.0.0.1:${(this.pages.address() as AddressInfo).port}/`
  }

  #start(name: string, args: string[]): ChildProcess {
    const started = spawn(join(programs, name), args, { stdio: ["ignore", "pipe", "inherit"], env: { ...process.env, HUXFLUX_LOG: "error", HUXFLUX_RELAY_LOG: "error" } })
    this.#processes.push(started)
    return started
  }

  async startRelay(): Promise<void> {
    this.#relay = this.#start("huxflux-relay", ["--listen", `127.0.0.1:${this.relayPort}`, "--hubs", "any"])
    await until(async () => (await fetch(`${this.relayUrl}/health`)).ok)
  }

  async stopRelay(): Promise<void> {
    await stop(this.#relay)
  }

  /** What a command says at the end. */
  async huxflux(...args: string[]): Promise<string> {
    const hub = this.hubUrl ? ["--hub", this.hubUrl] : []
    const listen = this.hubUrl ? ["--listen", new URL(this.hubUrl).host] : []
    const { stdout } = await run(join(programs, "huxflux"), ["--home", this.home, ...hub, ...listen, ...args])
    return stdout.trim().split("\n").at(-1) ?? ""
  }

  /** Asks the hub without the relay. */
  async direct(path: string, init: RequestInit = {}): Promise<unknown> {
    const headers = { "content-type": "application/json", authorization: `Bearer ${this.token}` }
    const answer = await fetch(new URL(path, this.hubUrl), { ...init, headers })
    if (!answer.ok) throw new Error(`${path}: ${answer.status} ${await answer.text()}`)
    return answer.status === 204 ? null : answer.json()
  }

  async addClient(name: string, code?: string): Promise<{ id: string; token: string }> {
    const created = code ?? ((await this.direct("/v1/pairing-codes", { method: "POST", body: '{"device":"client"}' })) as { code: string }).code
    const added = await this.direct("/v1/clients/pair", { method: "POST", body: JSON.stringify({ code: created, name }) })
    return added as { id: string; token: string }
  }

  /** A page in a browser of its own, which opens `link` if there is one. */
  async page(link?: string): Promise<Page> {
    const context = await this.browser.newContext()
    const page = await context.newPage()
    page.on("websocket", (socket) => {
      this.sockets.push(socket)
      const keep = ({ payload }: { payload: string | Buffer }) => void this.seen.push(Buffer.from(payload))
      socket.on("framesent", keep)
      socket.on("framereceived", keep)
    })
    await page.goto(link === undefined ? this.pageUrl : `${this.pageUrl}#${link}`)
    await page.waitForFunction(() => window.client !== undefined)
    return page
  }

  /** A page that was just paired. */
  async paired(name = "browser"): Promise<Page> {
    const page = await this.page(await this.huxflux("remote"))
    await page.evaluate(async (name) => void (window.hub = await window.client.pair(window.link!, name)), name)
    return page
  }

  async stop(): Promise<void> {
    await this.browser.close()
    this.pages.close()
    await Promise.all(this.#processes.map(stop))
    await rm(this.home, { recursive: true, force: true })
  }
}

async function servePage(url: string, response: import("node:http").ServerResponse): Promise<void> {
  const path = new URL(url, "http://page").pathname
  const file = path === "/" ? "/index.html" : path
  try {
    const content = await readFile(join(dist, file))
    // The strictest policy that the page works with, so that the README can name it.
    const policy = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' http://127.0.0.1:* ws://127.0.0.1:*"
    response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "text/plain", "content-security-policy": policy })
    response.end(content)
  } catch {
    response.writeHead(404).end()
  }
}

async function stop(running: ChildProcess | undefined): Promise<void> {
  if (!running || running.exitCode !== null || running.signalCode !== null) return
  const ended = new Promise((resolve) => running.once("exit", resolve))
  running.kill("SIGTERM")
  await ended
}

function listen(server: Server): Promise<void> {
  return new Promise((resolve) => server.listen(0, "127.0.0.1", resolve))
}

async function freePort(): Promise<number> {
  const server = createServer()
  await listen(server)
  const { port } = server.address() as AddressInfo
  await new Promise((resolve) => server.close(resolve))
  return port
}

export async function until(check: () => Promise<boolean>): Promise<void> {
  const end = Date.now() + 30_000
  while (!(await check().catch(() => false))) {
    if (Date.now() > end) throw new Error(`This never came true: ${check}`)
    await new Promise((resolve) => setTimeout(resolve, 50))
  }
}
