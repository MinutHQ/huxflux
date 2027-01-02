// The Common Artifacts packages are for any system, so nothing in them may need Huxflux.
import { execFileSync } from "node:child_process"
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"

const files = execFileSync("git", ["ls-files", "--cached", "--others", "--exclude-standard", "packages"], { encoding: "utf8" }).split("\n")
const problems = []
for (const file of files.filter((name) => name.endsWith("/package.json"))) {
  const { name, dependencies, devDependencies, peerDependencies } = JSON.parse(readFileSync(file, "utf8"))
  if (!name.startsWith("@common-artifacts/")) continue
  const needed = Object.keys({ ...dependencies, ...devDependencies, ...peerDependencies })
  for (const one of needed) if (/^@?huxflux/.test(one)) problems.push(`${file}: needs ${one}`)
  for (const source of files.filter((one) => one.startsWith(`${dirname(file)}/`) && /\.(ts|tsx|mjs)$/.test(one))) {
    if (/(from|import)\s*\(?["'](@huxflux\/|huxflux)/.test(readFileSync(join(source), "utf8"))) problems.push(`${source}: imports Huxflux`)
  }
}
if (problems.length > 0) {
  console.error(problems.join("\n"))
  process.exit(1)
}
console.info("The Common Artifacts packages stand alone.")
