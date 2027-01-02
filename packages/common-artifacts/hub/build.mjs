// Puts `outer.ts` into one file for the hub. With `--check`, it only says whether that file is up to date.
import { readFile, writeFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"

import { build } from "vite"

const path = (to) => fileURLToPath(new URL(to, import.meta.url))
const target = path("../../../crates/artifacts/src/outer.js")

const [{ output }] = await build({
  configFile: false,
  logLevel: "warn",
  root: path("."),
  build: {
    write: false,
    target: "es2022",
    minify: true,
    lib: { entry: path("outer.ts"), formats: ["iife"], name: "outer", fileName: "outer" },
  },
})
const made = `/* Made by packages/common-artifacts/hub/build.mjs */\n${output[0].code.trim()}\n`
if (made.includes("</")) throw new Error("This would end its script element.")
if (!process.argv.includes("--check")) await writeFile(target, made)
else if ((await readFile(target, "utf8")) !== made) {
  console.error("crates/artifacts/src/outer.js is out of date. Run node packages/common-artifacts/hub/build.mjs")
  process.exit(1)
}
