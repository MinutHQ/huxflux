import { answerEditing, createEditing, MemoryDocuments } from "@common-artifacts/editing"
import { createArtifacts, type Caller } from "@common-artifacts/sdk/server"
import { memoryHost } from "@common-artifacts/sdk/testing"
import { createReadStream } from "node:fs"
import { createServer, type IncomingMessage, type ServerResponse } from "node:http"
import { extname, join } from "node:path"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"

const FILES: Record<string, [name: string, content: string]> = {
  markdown: ["trip.md", "# Trip\n\nWe leave on Friday.\n"],
  html: ["index.html", "<!doctype html><title>Trip</title><h1>Trip</h1><p>We leave on Friday.</p>"],
}
const person = (id: string): Caller => ({ actingAs: "person", person: { id, name: id === "ada" ? "Ada" : "Grace" } })

const host = memoryHost({ spaces: [{ id: "team", name: "Team", fileScope: "team", members: ["ada", "grace"] }] })
const artifacts = createArtifacts(host)
const ids = new Map<string, string>()
for (const [kind, [path, content]] of Object.entries(FILES)) {
  const { artifact } = await artifacts.publish(person("ada"), { space: "team", title: "Trip", text: "A trip", files: [{ path, content }] })
  host.store.share(artifact.id, "grace", ["read", "write"], ["read", "write"])
  ids.set(kind, artifact.id)
}

const documents = new MemoryDocuments()
const begin = () => createEditing({ artifacts, documents })
let editing = begin()
const streams = new Set<ServerResponse>()

/** Like a process that is gone at once: no goodbye, and nothing is saved. */
async function crash(): Promise<void> {
  editing = begin()
  for (const stream of streams) stream.destroy()
  await editing.resume()
}

async function answer(from: IncomingMessage, to: ServerResponse): Promise<void> {
  const url = new URL(from.url ?? "/", "http://127.0.0.1")
  const [, what, kind = "", , rest = ""] = url.pathname.split("/")
  if (what === "crash") return void (await crash(), to.end())
  if (what !== "artifacts") {
    const file = url.pathname === "/" ? "index.html" : url.pathname
    const types: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" }
    to.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" })
    return pipeline(createReadStream(join(import.meta.dirname, "dist", file)), to)
  }
  const caller = person(String(from.headers["x-person"]))
  const artifact = ids.get(kind) ?? ""
  const gone = new AbortController()
  to.on("close", () => gone.abort())
  const body = from.method === "POST" ? { body: Readable.toWeb(from) as ReadableStream, duplex: "half" as const } : {}
  const request = new Request(url, { method: from.method ?? "GET", signal: gone.signal, ...body })
  const response = await answerEditing(editing, { request, caller, artifact, rest, device: "Web" }, console.error)
  if (rest === "") streams.add(to)
  to.writeHead(response.status, Object.fromEntries(response.headers))
  if (response.body) for await (const part of response.body) to.write(part)
  to.end()
}

createServer((from, to) => void answer(from, to).catch(() => to.destroy())).listen(Number(process.env.PORT), "127.0.0.1", () => console.info("ready"))
