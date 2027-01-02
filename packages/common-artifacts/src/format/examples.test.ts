import { readFileSync } from "node:fs"
import { describe, expect, it } from "vitest"

import { kindOf, makeManifest, pathProblem, readManifest } from "./index.ts"

/** The files that the libraries for all languages agree on. */
const read = (name: string) =>
  JSON.parse(readFileSync(new URL(`../../../../crates/commonartifacts/examples/${name}.json`, import.meta.url), "utf8"))

describe("the shared examples", () => {
  it("have the right manifests", () => {
    const { right, wrong } = read("manifests")
    for (const { about, id, manifest } of right) expect(readManifest(manifest, id).id, about).toBe(id)
    for (const { about, manifest, error } of wrong) {
      expect(() => readManifest(manifest), about).toThrow(expect.objectContaining({ code: error }))
    }
    expect(right.length * wrong.length).toBeGreaterThan(0)
  })

  it("have the right kinds", () => {
    const { making, types } = read("kinds")
    const file = { path: "a", type: "text/plain", size: 1, sha256: "a".repeat(64) }
    const make = (kind: string) => () => makeManifest({ title: "a", text: "a", kind, files: [file] })
    for (const kind of making.right) expect(make(kind), kind).not.toThrow()
    for (const kind of making.wrong) expect(make(kind), kind).toThrow("kind")
    for (const [type, kind] of types) expect(kindOf(type), type).toBe(kind)
    expect(making.right.length * making.wrong.length * types.length).toBeGreaterThan(0)
  })

  it("have the right paths", () => {
    const { right, wrong } = read("paths")
    for (const path of right) expect(pathProblem(path), path).toBeNull()
    for (const path of wrong) expect(pathProblem(path), path).not.toBeNull()
  })
})
