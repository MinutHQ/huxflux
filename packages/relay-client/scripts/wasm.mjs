// Builds the WebAssembly part. Needs Rust, clang, and `wasm-bindgen` in the version that Cargo.lock names.
import { execFile } from "node:child_process"
import { existsSync } from "node:fs"
import { readFile, stat } from "node:fs/promises"
import { promisify } from "node:util"
import { fileURLToPath } from "node:url"
import { brotliCompressSync, gzipSync } from "node:zlib"

const run = promisify(execFile)
const root = fileURLToPath(new URL("../../../", import.meta.url))
const out = fileURLToPath(new URL("../wasm/", import.meta.url))
const target = "wasm32-unknown-unknown"

const lock = await readFile(`${root}Cargo.lock`, "utf8")
const wanted = /name = "wasm-bindgen"\nversion = "(.+)"/.exec(lock)?.[1]
const found = await run("wasm-bindgen", ["--version"]).then(({ stdout }) => stdout.trim().split(" ")[1], () => "none")
if (found !== wanted) {
  throw new Error(`wasm-bindgen ${wanted} is needed, and ${found} is installed: https://github.com/wasm-bindgen/wasm-bindgen/releases`)
}

await run("rustup", ["target", "add", target], { cwd: root })
const { stdout } = await run("cargo", ["metadata", "--no-deps", "--format-version=1", "--locked"], { cwd: root, maxBuffer: 1 << 26 })
const { target_directory: folder } = JSON.parse(stdout)
const args = ["build", "--locked", "-p", "huxflux-browser", "--lib", "--target", target, "--profile", "browser"]
// Without the paths of this computer, so that every computer builds the same.
const flags = [`--remap-path-prefix=${root}=/`, `--remap-path-prefix=${process.env.CARGO_HOME ?? `${process.env.HOME}/.cargo`}=/cargo`]
const env = { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") }
await run("cargo", args, { cwd: root, env, maxBuffer: 1 << 26 })
const built = `${folder}/${target}/browser/huxflux_browser.wasm`
if (!existsSync(built)) throw new Error(`${built} is missing`)
await run("wasm-bindgen", ["--target", "web", "--remove-name-section", "--remove-producers-section", "--out-dir", out, built])

const file = `${out}huxflux_browser_bg.wasm`
const bytes = await readFile(file)
const kb = (size) => `${Math.round(size / 1024)} KB`
console.info(`${kb((await stat(file)).size)}, ${kb(gzipSync(bytes, { level: 9 }).length)} with gzip, ${kb(brotliCompressSync(bytes).length)} with Brotli`)
