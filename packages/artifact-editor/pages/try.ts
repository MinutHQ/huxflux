// Starts the example hub with an artifact, and a page to edit it. `--page` makes it a web page instead of Markdown. Prints the address for two windows.
import { spawn } from "node:child_process"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"
import { createServer } from "vite"

import { Hub, publishing } from "./hub.ts"
import { THINGS } from "./things.ts"

const program = process.env.HUXFLUX_EXAMPLE
const args = ["--empty", "--listen", process.env.LISTEN ?? "127.0.0.1:4700"]
const options = { stdio: ["ignore", "pipe", "inherit"] as ["ignore", "pipe", "inherit"] }
const example = program
  ? spawn(program, args, options)
  : spawn("cargo", ["run", "-p", "huxflux-example", "--", ...args], { ...options, cwd: fileURLToPath(new URL("../../..", import.meta.url)) })
example.on("exit", (code) => process.exit(code ?? 1))
// The example hub removes its folder before it ends.
for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => example.kill("SIGINT"))

const values = new Map<string, string>()
for await (const line of createInterface({ input: example.stdout })) {
  const [, name, value] = /^export (\w+)=(.*)$/.exec(line) ?? []
  if (name && value) values.set(name, value)
  if (name === "MACHINE") break
}
const hub = new Hub(values.get("HUB") ?? "", values.get("LOCAL_TOKEN") ?? "")
const thing = process.argv.includes("--page") ? "html" : "markdown"
const message = { text: publishing(THINGS[thing].files(0), { title: THINGS[thing].title, text: "What we plan." }) }
const { id: agent } = await hub.ask<{ id: string }>("/v1/agents", { harness: "scripted", machine: values.get("MACHINE"), message })
const artifact = await hub.until(async () => {
  const { data } = await hub.ask<{ data: Array<{ id: string }> }>(`/v1/artifacts?agent=${agent}`)
  return data[0]?.id
})
const configFile = fileURLToPath(new URL("./vite.config.ts", import.meta.url))
const pages = await createServer({ configFile, logLevel: "error", server: { host: "127.0.0.1", port: Number(process.env.PORT ?? 4701) } })
await pages.listen()
const address = new URL("edit.html", pages.resolvedUrls?.local[0])
address.hash = new URLSearchParams({ hub: hub.url, token: hub.token, artifact, kind: thing }).toString()
process.stdout.write(`\nOpen this address in two windows:\n\n${address.href}\n\nStop with Ctrl+C.\n`)
