// Starts the server and the web page, on one address. Only this computer can reach it.
import { createServer, type IncomingMessage, type ServerResponse } from "node:http"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"
import type { ReadableStream } from "node:stream/web"
import { fileURLToPath } from "node:url"
import { createServer as createPages } from "vite"

import { answer } from "./api.ts"
import { Home } from "./home.ts"

const port = Number(process.env.PORT ?? 4800)
const home = new Home()
await home.begin()
const server = createServer()
const configFile = fileURLToPath(new URL("../vite.config.ts", import.meta.url))
const pages = await createPages({ configFile, server: { middlewareMode: true, hmr: { server } }, appType: "mpa", logLevel: "warn" })

/** So that no other web page can send something here, also not with a name that leads to this computer. */
function isOurs({ headers }: IncomingMessage): boolean {
  const hosts = [`127.0.0.1:${port}`, `localhost:${port}`]
  return hosts.includes(headers.host ?? "") && (headers.origin === undefined || hosts.includes(headers.origin.replace("http://", "")))
}

async function pass(incoming: IncomingMessage, outgoing: ServerResponse): Promise<void> {
  const gone = new AbortController()
  outgoing.on("close", () => gone.abort())
  const { method = "GET", headers } = incoming
  const hasBody = method !== "GET" && method !== "HEAD"
  const given = Object.entries(headers).filter((pair): pair is [string, string] => typeof pair[1] === "string")
  const body = hasBody ? { body: Readable.toWeb(incoming) as BodyInit, duplex: "half" } : {}
  const request = new Request(`http://${headers.host}${incoming.url}`, { method, headers: given, signal: gone.signal, ...body })
  const { status, headers: said, body: content } = await answer(home, request)
  outgoing.writeHead(status, Object.fromEntries(said))
  if (!content) return void outgoing.end()
  outgoing.flushHeaders()
  await pipeline(Readable.fromWeb(content as ReadableStream), outgoing)
}

server.on("request", (incoming, outgoing) => {
  if (!isOurs(incoming)) return void outgoing.writeHead(403).end("Open this page by its own address.")
  if (!incoming.url?.startsWith("/api/")) return pages.middlewares(incoming, outgoing)
  // Somebody who goes away in the middle is nothing to report.
  pass(incoming, outgoing).catch((error: unknown) => outgoing.destroyed || (console.error(error), outgoing.destroy()))
})
server.listen(port, "127.0.0.1", () => console.info(`\nCommon Artifacts example: http://127.0.0.1:${port}\n\nEverything is in memory and is gone when this stops. Stop with Ctrl+C.\n`))

for (const signal of ["SIGINT", "SIGTERM"] as const) {
  process.once(signal, () => {
    void home.editing.close().finally(() => process.exit(0))
  })
}
