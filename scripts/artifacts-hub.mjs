/** A hub with nothing in it, and an app that is paired with it, for the checks of artifacts. */
import { execFileSync, spawn } from "node:child_process"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"

export const root = fileURLToPath(new URL("..", import.meta.url))

async function addressOf(started) {
  for await (const line of createInterface({ input: started.stdout })) return line
  throw new Error("The hub didn't start.")
}

/** `request` gives the status and the content of every answer. `end` stops the hub and removes its folder. */
export async function startHub() {
  const program = join(process.env.HUXFLUX_PROGRAMS ?? join(root, "target/debug"), "huxflux")
  const home = mkdtempSync(join(tmpdir(), "huxflux-artifacts-"))
  const hub = spawn(program, ["--home", home, "--listen", "127.0.0.1:0", "hub"], {
    stdio: ["ignore", "pipe", "inherit"],
    env: { ...process.env, HUXFLUX_LOG: "error" },
  })
  const ended = new Promise((resolve) => hub.once("close", resolve))
  const end = async () => {
    hub.kill("SIGTERM")
    await ended
    rmSync(home, { recursive: true, force: true })
  }
  try {
    const address = await addressOf(hub)
    let token
    const request = async (method, path, content) => {
      const answer = await fetch(new URL(path, address), {
        method,
        headers: {
          "content-type": "application/json",
          ...(method === "POST" && { "idempotency-key": crypto.randomUUID() }),
          ...(token && { authorization: `Bearer ${token}` }),
        },
        ...(content !== undefined && { body: JSON.stringify(content) }),
      })
      const text = await answer.text()
      return { status: answer.status, content: text ? JSON.parse(text) : undefined }
    }
    const pair = execFileSync(program, ["--home", home, "--hub", address, "--listen", new URL(address).host, "pair", "client"])
    const code = pair.toString().trim().split("\n").at(-1)
    token = (await request("POST", "/v1/clients/pair", { code, name: "Laptop" })).content.token
    return { address, request, end }
  } catch (error) {
    await end()
    throw error
  }
}
