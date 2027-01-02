import { execFileSync } from "node:child_process"
import { fileURLToPath } from "node:url"
import { expect, it } from "vitest"

it("the hub has the script that this makes now", () => {
  const build = fileURLToPath(new URL("build.mjs", import.meta.url))
  expect(() => execFileSync(process.execPath, [build, "--check"], { stdio: "pipe" })).not.toThrow()
})
