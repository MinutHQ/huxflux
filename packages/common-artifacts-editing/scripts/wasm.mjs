// Builds the WebAssembly part. Needs Rust, and `wasm-bindgen` in the version that Cargo.lock names.
import { execFileSync } from "node:child_process"
import { readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"

const root = fileURLToPath(new URL("../../../", import.meta.url))
const out = fileURLToPath(new URL("../wasm/", import.meta.url))
const target = "wasm32-unknown-unknown"
const run = (program, args) => execFileSync(program, args, { cwd: root, stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1 << 26 }).toString()

const wanted = /name = "wasm-bindgen"\nversion = "(.+)"/.exec(readFileSync(`${root}Cargo.lock`, "utf8"))?.[1]
let found = "none"
try {
  found = run("wasm-bindgen", ["--version"]).trim().split(" ")[1]
} catch {}
if (found !== wanted) {
  throw new Error(`wasm-bindgen ${wanted} is needed, and ${found} is installed. Run: cargo install wasm-bindgen-cli --version ${wanted} --locked`)
}
run("rustup", ["target", "add", target])
run("cargo", ["build", "--locked", "-p", "huxflux-merging", "--lib", "--target", target, "--profile", "browser"])
const { target_directory: folder } = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version=1", "--locked"]))
const built = `${folder}/${target}/browser/huxflux_merging.wasm`
run("wasm-bindgen", ["--target", "web", "--remove-name-section", "--remove-producers-section", "--out-dir", out, built])
