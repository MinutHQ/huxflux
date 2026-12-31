/** Starts a hub with nothing in it, and lets the TypeScript library for Common Artifacts use it as a home. */
import { execFileSync, spawn, spawnSync } from "node:child_process"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"

const root = fileURLToPath(new URL("..", import.meta.url))
const program = join(process.env.HUXFLUX_PROGRAMS ?? join(root, "target/debug"), "huxflux")
const home = mkdtempSync(join(tmpdir(), "huxflux-artifacts-"))
const hub = spawn(program, ["--home", home, "--listen", "127.0.0.1:0", "hub"], {
  stdio: ["ignore", "pipe", "inherit"],
  env: { ...process.env, HUXFLUX_LOG: "error" },
})
const ended = new Promise((resolve) => hub.once("close", resolve))

async function addressOf(started) {
  for await (const line of createInterface({ input: started.stdout })) return line
  throw new Error("The hub didn't start.")
}

async function newToken(address) {
  const pair = execFileSync(program, ["--home", home, "--hub", address, "--listen", new URL(address).host, "pair", "client"])
  const code = pair.toString().trim().split("\n").at(-1)
  const answer = await fetch(new URL("/v1/clients/pair", address), {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Laptop" }),
  })
  if (!answer.ok) throw new Error(`The hub refuses a new client with status ${answer.status}.`)
  return (await answer.json()).token
}

try {
  const address = await addressOf(hub)
  const token = await newToken(address)
  const { status } = spawnSync("pnpm", ["--filter", "@common-artifacts/sdk", "test:server"], {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, ARTIFACTS_ADDRESS: address, ARTIFACTS_TOKEN: token, ARTIFACTS_SPACE: "general" },
  })
  process.exitCode = status ?? 1
} finally {
  hub.kill("SIGTERM")
  await ended
  rmSync(home, { recursive: true, force: true })
}
