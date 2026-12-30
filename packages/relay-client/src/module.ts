import init, * as module from "../wasm/huxflux_browser"

let loading: Promise<typeof module> | undefined

/** Downloads the WebAssembly part when it is first needed. */
export function loadModule(): Promise<typeof module> {
  loading ??= init().then(() => module)
  // A lost connection shouldn't stay the answer until the page is loaded again.
  loading.catch(() => (loading = undefined))
  return loading
}
