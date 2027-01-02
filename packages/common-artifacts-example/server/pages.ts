import type { ServerResponse } from "node:http"
import { extname } from "node:path"
import { fileURLToPath } from "node:url"
import { build, type Rolldown } from "vite"

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
}

/** Builds the web pages. Returns what answers a request for one of their files. */
export async function buildPages(): Promise<(path: string, outgoing: ServerResponse) => void> {
  const configFile = fileURLToPath(new URL("../vite.config.ts", import.meta.url))
  const { output } = (await build({ configFile, logLevel: "warn", build: { write: false } })) as Rolldown.RolldownOutput
  const files = new Map(output.map((one) => [`/${one.fileName}`, Buffer.from(one.type === "chunk" ? one.code : one.source)]))
  return (path, outgoing) => {
    const name = path === "/" ? "/index.html" : path
    const content = files.get(name)
    if (!content) return void outgoing.writeHead(404).end("There is no such page.")
    // The name of every other file changes with its content.
    const kept = name.endsWith(".html") ? "no-cache" : "max-age=31536000, immutable"
    outgoing.writeHead(200, { "content-type": TYPES[extname(name)] ?? "application/octet-stream", "cache-control": kept })
    outgoing.end(content)
  }
}
