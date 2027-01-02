import { readFile } from "node:fs/promises"

import { initSync, SharedDocument } from "../wasm/huxflux_merging.js"

export { SharedDocument }

let loading: Promise<void> | undefined

/** Loads the WebAssembly part once. */
export function loadMerging(): Promise<void> {
  loading ??= readFile(new URL("../wasm/huxflux_merging_bg.wasm", import.meta.url)).then(
    (module) => void initSync({ module }),
    (cause: unknown) => {
      loading = undefined
      throw new Error("The WebAssembly part is missing. Run `pnpm --filter @common-artifacts/editing wasm` first.", { cause })
    },
  )
  return loading
}

/** IDs of editors, and of the server's own changes. Loro has numbers up to 2^64, and two must never be the same. */
export const newPeer = () => String(crypto.getRandomValues(new BigUint64Array(1))[0]! >> 1n)

export const toBase64 = (bytes: Uint8Array) => Buffer.from(bytes).toString("base64")
