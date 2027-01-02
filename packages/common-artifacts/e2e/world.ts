import { createSocket } from "node:dgram"
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http"
import type { AddressInfo } from "node:net"
import { Readable } from "node:stream"
import { fileURLToPath } from "node:url"
import { chromium, type Browser, type LaunchOptions, type Page } from "playwright"
import { build } from "vite"

import { describeFile, type PackedFile } from "../src/format/index.ts"
import { outerPage, pageFile, probeFile } from "../src/view/index.ts"

type Answer = (path: string, request: Request) => Response | Promise<Response>

export async function serve(answer: Answer): Promise<{ server: Server; address: string }> {
  const server = createServer((request, response) => void respond(answer, request, response))
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
  return { server, address: `http://127.0.0.1:${(server.address() as AddressInfo).port}` }
}

export async function respond(answer: Answer, from: IncomingMessage, to: ServerResponse): Promise<void> {
  const url = `http://${from.headers.host}${from.url}`
  const headers = Object.entries(from.headers).map(([name, value]): [string, string] => [name, String(value)])
  const made = await answer(new URL(url).pathname, new Request(url, { method: from.method ?? "GET", headers }))
  to.writeHead(made.status, [...made.headers].flat())
  if (made.body) Readable.fromWeb(made.body as Parameters<typeof Readable.fromWeb>[0]).pipe(to)
  else to.end()
}

/** Someone who waits for a page to send them something. */
export class Listener {
  heard: string[] = []
  readonly #udp = createSocket("udp4")
  #web: Server | undefined
  webPort = 0
  callPort = 0

  async start(): Promise<this> {
    const { server } = await serve((path) => (this.heard.push(path), new Response("x")))
    server.on("upgrade", ({ url }, socket) => (this.heard.push(url ?? ""), socket.destroy()))
    this.#web = server
    this.webPort = (server.address() as AddressInfo).port
    this.#udp.on("message", () => this.heard.push("udp"))
    await new Promise<void>((resolve) => this.#udp.bind(0, "127.0.0.1", resolve))
    this.callPort = this.#udp.address().port
    return this
  }

  stop(): void {
    this.#web?.close()
    this.#udp.close()
  }
}

/** A system that shows pages, and an app that uses it. Both are other origins. */
export class World {
  allowedHosts: string[] = []
  /** Leaves out the header that only new browsers know, to be like an older one. */
  isForOldBrowser = false
  readonly #pages = new Map<string, Map<string, { file: PackedFile; text: string }>>()
  readonly #servers: Server[] = []
  /** A page that the app itself serves, without any rules. */
  bare = ""
  view = ""
  app = ""

  readonly browser: Browser

  private constructor(browser: Browser) {
    this.browser = browser
  }

  static async start(options: LaunchOptions = {}): Promise<World> {
    const world = new World(await chromium.launch(options))
    const main = await bundled()
    const page = '<!doctype html><title>app</title><body><script src="/main.js"></script>'
    const app = await serve((path) => {
      const isScript = path === "/main.js"
      const body = isScript ? main : path === "/bare" ? world.bare : page
      return new Response(body, { headers: { "content-type": isScript ? "text/javascript" : "text/html" } })
    })
    const view = await serve((path, request) => world.#show(path, request))
    world.#servers.push(app.server, view.server)
    world.app = app.address
    world.view = view.address
    return world
  }

  async stop(): Promise<void> {
    await this.browser.close()
    for (const server of this.#servers) server.close()
  }

  async publish(name: string, files: Record<string, string>): Promise<string> {
    const packed = Object.entries(files).map(async ([path, text]) =>
      [path, { file: await describeFile(path, text), text }] as const)
    this.#pages.set(name, new Map(await Promise.all(packed)))
    return `${this.view}/${name}/`
  }

  async open(address: string): Promise<Page> {
    const page = await (await this.browser.newContext()).newPage()
    await page.goto(address)
    return page
  }

  async #show(path: string, request: Request): Promise<Response> {
    const answer = await this.#answer(path, request)
    if (this.isForOldBrowser) answer.headers.delete("connection-allowlist")
    return answer
  }

  #answer(path: string, request: Request): Response | Promise<Response> {
    const [, name = "", kind, ...rest] = path.split("/")
    const base = `${this.view}/${name}/`
    if (name === "probe") return probeFile(path.slice("/probe/".length), base)
    const files = this.#pages.get(name)
    if (!files) return new Response("app of the host", { headers: { "access-control-allow-origin": "*" } })
    const folder = `${base}c/`
    if (kind !== "c") {
      const { html, headers } = outerPage({ entry: "index.html" }, { folder, embedder: `${this.app}/` })
      return new Response(html, { headers })
    }
    return pageFile({
      manifest: { files: [...files.values()].map(({ file }) => file) },
      path: rest.join("/"),
      folder,
      allowedHosts: this.allowedHosts,
      request,
      open: async (file) => new Blob([files.get(file.path)?.text ?? ""]).stream(),
    })
  }
}

async function bundled(): Promise<string> {
  const entry = fileURLToPath(new URL("./page/main.ts", import.meta.url))
  const lib = { entry, formats: ["iife" as const], name: "app" }
  const built = await build({ configFile: false, logLevel: "error", build: { write: false, lib } })
  const [first] = Array.isArray(built) ? built : [built]
  if (!first || !("output" in first)) throw new Error("The app wasn't built")
  return first.output[0].code
}
