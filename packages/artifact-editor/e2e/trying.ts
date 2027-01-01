import { spawn } from "node:child_process"
import { join } from "node:path"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"

const programs = process.env.HUXFLUX_PROGRAMS ?? fileURLToPath(new URL("../../../target/debug", import.meta.url))

export interface Trying {
  address: string
  end: () => Promise<unknown>
}

/** The same command as in the guide, with the example hub, its agent and its machine. */
export async function tryIt(...args: string[]): Promise<Trying> {
  const env = { ...process.env, HUXFLUX_EXAMPLE: join(programs, "huxflux-example"), LISTEN: "127.0.0.1:0", PORT: "0" }
  const script = fileURLToPath(new URL("../pages/try.ts", import.meta.url))
  const trying = spawn(process.execPath, [script, ...args], { env, stdio: ["ignore", "pipe", "inherit"] })
  const end = () => {
    const ended = new Promise((done) => trying.once("exit", done))
    trying.kill("SIGTERM")
    return ended
  }
  for await (const line of createInterface({ input: trying.stdout })) if (line.startsWith("http")) return { address: line, end }
  throw new Error("It ended without an address.")
}
