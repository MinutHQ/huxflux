/** Starts a hub with nothing in it, and lets the TypeScript library for Common Artifacts use it as a home, with the
 * same kind of key that the user gives to another system. */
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

async function post(address, path, content, token) {
  const answer = await fetch(new URL(path, address), {
    method: "POST",
    headers: { "content-type": "application/json", ...(token && { authorization: `Bearer ${token}` }) },
    body: JSON.stringify(content),
  })
  if (!answer.ok) throw new Error(`The hub refuses ${path} with status ${answer.status}.`)
  return answer.json()
}

async function newKey(address) {
  const pair = execFileSync(program, ["--home", home, "--hub", address, "--listen", new URL(address).host, "pair", "client"])
  const code = pair.toString().trim().split("\n").at(-1)
  const { token } = await post(address, "/v1/clients/pair", { code, name: "Laptop" })
  const all = { name: "Another system", reach: { kind: "everything" }, can: ["read", "use", "comment", "write"] }
  return (await post(address, "/v1/artifact-keys", all, token)).key
}

try {
  const address = await addressOf(hub)
  const key = await newKey(address)
  const { status } = spawnSync("pnpm", ["--filter", "@common-artifacts/sdk", "test:server"], {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, ARTIFACTS_ADDRESS: address, ARTIFACTS_TOKEN: key, ARTIFACTS_SPACE: "general" },
  })
  process.exitCode = status ?? 1
} finally {
  hub.kill("SIGTERM")
  await ended
  rmSync(home, { recursive: true, force: true })
}
