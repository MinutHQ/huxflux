import { readFileSync } from "node:fs"
import { expect, it } from "vitest"

/** All files that a part loads when it runs. Types don't count, because nothing is left of them. */
function loadedBy(file: URL, all = new Set<string>()): Set<string> {
  if (all.has(file.href)) return all
  all.add(file.href)
  const code = readFileSync(file, "utf8")
  for (const [, from = ""] of code.matchAll(/^(?:import|export)(?! type)[^"]*? from "([^"]+)"/gm)) {
    if (from.startsWith(".")) loadedBy(new URL(from, file), all)
    else all.add(from)
  }
  return all
}

it.each(["client", "format", "view"])("%s needs nothing from Node, and never loads the server", (part) => {
  const all = [...loadedBy(new URL(`./${part}/index.ts`, import.meta.url))]
  expect(all.length).toBeGreaterThan(5)
  expect(all.filter((name) => name.includes("/src/server/") || !name.startsWith("file:"))).toEqual([])
})
