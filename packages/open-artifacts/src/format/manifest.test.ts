import { describe, expect, it } from "vitest"

import { makeManifest, ManifestError, readManifest, type NewManifest, type PackedFile } from "./index.ts"

const file = (path: string, type = "text/html"): PackedFile => ({ path, type, size: 5, sha256: "a".repeat(64) })
const fields: NewManifest = {
  title: "Sales",
  text: "Sales per region.",
  files: [file("index.html"), file("a/app.js")],
  madeBy: { name: "Report agent" },
}
const json = () => new TextDecoder().decode(makeManifest(fields).bytes)

function problemsOf(work: () => unknown): string[] {
  try {
    work()
  } catch (error) {
    if (error instanceof ManifestError) return error.message.split("\n")
    throw error
  }
  return []
}

const changed = (change: object) => () => readManifest(JSON.stringify({ ...JSON.parse(json()), ...change }))

describe("making a manifest", () => {
  it("gives the same ID as the library for Rust", () => {
    expect(makeManifest(fields).id).toBe("9680b3b5f9ec6323d4ce93df0510caa4a464f581456a2bd3a21338adc2da8ed6")
  })

  it("finds the kind and the entry in the files", () => {
    const made = (files: PackedFile[], more = {}) => {
      const { kind, entry } = makeManifest({ ...fields, files, ...more }).manifest
      return [kind, entry]
    }
    expect(made([file("a.md", "text/markdown"), file("index.html")])).toEqual(["html", "index.html"])
    expect(made([file("a.png", "image/png"), file("a.md", "text/markdown")])).toEqual(["image", "a.png"])
    const both = [file("a.png", "image/png"), file("a.md", "text/markdown")]
    expect(made(both, { kind: "markdown" })).toEqual(["markdown", "a.md"])
    expect(made(both, { kind: "com.acme.molecule" })).toEqual(["com.acme.molecule", "a.png"])
    expect(problemsOf(() => made(both, { kind: "molecule" }))[0]).toMatch(/^kind: must be markdown, html, /)
    expect(problemsOf(() => made([]))).toEqual(['entry: "" must be the path of one of the files'])
  })
})

describe("reading a manifest", () => {
  it("keeps the exact bytes and what it doesn't know", () => {
    const text = ` ${json().replace("{", '{"later":[1],')}`
    const read = readManifest(text)
    expect(new TextDecoder().decode(read.bytes)).toBe(text)
    expect(read.manifest.later).toEqual([1])
    expect(read.id).not.toBe(makeManifest(fields).id)
    expect(readManifest(read.bytes, read.id)).toEqual(read)
    expect(problemsOf(() => readManifest(json(), read.id))[0]).toContain("instead of")
  })

  it("isn't changed by whoever gave the bytes", () => {
    const bytes = new TextEncoder().encode(json())
    const read = readManifest(bytes)
    bytes.fill(0)
    expect(readManifest(read.bytes).id).toBe(read.id)
  })

  it("names every field that is wrong, and why", () => {
    const files = [file("../x"), { ...file("a"), size: -1, sha256: "A" }, file("a"), "b"]
    expect(problemsOf(changed({ title: " ", text: 5, files, entry: "c", network: [1], madeBy: {} }))).toEqual([
      "title: must not be empty",
      "text: must be a text",
      'files[0].path: must not contain ".."',
      "files[1].size: must be the number of bytes",
      "files[1].sha256: must be 64 lowercase hexadecimal digits",
      'files[2].path: "a" is there twice',
      "files[3]: must be an object",
      'entry: "c" must be the path of one of the files',
      "network: must be a list of hosts",
      "madeBy.name: is missing",
    ])
    expect(problemsOf(changed({ format: 2, title: "" }))).toEqual([
      "format: must be 1, the only format that is known here",
    ])
    const many = Array.from({ length: 30 }, () => file(""))
    expect(problemsOf(changed({ files: many })).at(-1)).toBe("and 21 more")
  })

  it("checks what a page saves", () => {
    expect(problemsOf(changed({ data: { votes: { onePerPerson: true, later: 1 }, "a-b_1": {} } }))).toEqual([])
    expect(problemsOf(changed({ data: { "a/b": {}, x: { see: "own", change: "all" }, y: { add: "all" } } }))).toEqual([
      "data.a/b: must have a name of 1 to 64 letters from A to Z, digits, - or _",
      'data.x.change: must not be "all" if `see` is "own"',
      'data.y.add: must be "use" or "write"',
    ])
    const many = Object.fromEntries(Array.from({ length: 51 }, (_, index) => [`c${index}`, {}]))
    expect(problemsOf(changed({ data: many }))).toEqual(["data: must have at most 50 collections"])
  })

  it("refuses JSON that systems read differently", () => {
    const wrong = (from: string, to: string) => {
      const text = json().replace(from, () => to)
      expect(text).not.toBe(json())
      return problemsOf(() => readManifest(text))[0]
    }
    expect(wrong('"format":1', '"format":1.0')).toMatch(/^format: must be a whole number/)
    expect(wrong('"size":5', '"size":5e0')).toMatch(/^files\[0\]\.size: must be a whole number/)
    expect(wrong("{", '{"t\\u0069tle":"Other",')).toBe("title: must be there only once")
    expect(wrong('"size":5', '"size":5,"path":"b"')).toBe("files[0].path: must be there only once")
    expect(wrong("Sales", "\\ud83d")).toMatch(/^title: has half of a letter/)
    expect(wrong("{", '{"later":1e999,')).toBe("later: is too large")
    expect(wrong("{", `{"later":${"[".repeat(127)}${"]".repeat(127)},`)).toBe("The manifest is nested too deeply.")
    expect(problemsOf(() => readManifest(json().replace("Sales", "\ud83d")))[0]).toContain("half of a letter")
    expect(problemsOf(() => readManifest(`\ufeff${json()}`))[0]).toContain("isn't JSON")
    expect(problemsOf(() => readManifest(Uint8Array.of(0x22, 0xff, 0x22)))).toEqual(["The manifest isn't UTF-8."])
    expect(readManifest(json().replace("{", '{"later":1,"later":[1.0,"\\ud83d\\ude00"],')).manifest.later).toEqual([1, "😀"])
  })

  it("takes `null` for a field that can be missing", () => {
    expect(readManifest(json().replace('"network":[]', '"preview":null')).manifest).toMatchObject({ network: [] })
    expect(problemsOf(changed({ network: null }))).toEqual(["network: must be a list of hosts"])
  })
})
