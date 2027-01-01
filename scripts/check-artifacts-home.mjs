/** Starts a hub with nothing in it, and lets the TypeScript library for Common Artifacts use it as a home, with the
 * same kind of key that the user gives to another system. */
import { spawnSync } from "node:child_process"

import { root, startHub } from "./artifacts-hub.mjs"

const { address, request, end } = await startHub()
try {
  const all = { name: "Another system", reach: { kind: "everything" }, can: ["read", "use", "comment", "write"] }
  const { status: made, content } = await request("POST", "/v1/artifact-keys", all)
  if (!content?.key) throw new Error(`The hub gives no key, with status ${made}.`)
  const { status } = spawnSync("pnpm", ["--filter", "@common-artifacts/sdk", "test:server"], {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, ARTIFACTS_ADDRESS: address, ARTIFACTS_TOKEN: content.key, ARTIFACTS_SPACE: "general" },
  })
  process.exitCode = status ?? 1
} finally {
  await end()
}
