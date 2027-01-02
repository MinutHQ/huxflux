import { createHash, randomBytes } from "node:crypto"
import { describe, expect, it } from "vitest"

import { checkedContent, describeFile, hashContent, kindOf, mediaTypeOf, Sha256, sha256 } from "./index.ts"

const expected = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex")

describe("hashing", () => {
  it("is right for every length, whole and in parts", () => {
    const bytes = randomBytes(300)
    for (let length = 0; length <= bytes.length; length++) {
      const part = bytes.subarray(0, length)
      expect(sha256(part)).toBe(expected(part))
      const cut = (length * 7) % (length + 1)
      const hash = new Sha256().update(part.subarray(0, cut)).update(part.subarray(cut))
      expect(hash.size).toBe(length)
      expect(hash.digest()).toBe(expected(part))
    }
  })

  it("takes all kinds of content", async () => {
    const proof = { sha256: expected(Buffer.from("höhe")), size: 5 }
    const bytes = new TextEncoder().encode("höhe")
    for (const content of ["höhe", bytes, new Blob([bytes]), new Blob([bytes]).stream()]) {
      expect(await hashContent(content)).toEqual(proof)
    }
    expect(await describeFile("a/b.HTML", "höhe")).toEqual({ path: "a/b.HTML", type: "text/html", ...proof })
  })
})

describe("a checked file", () => {
  const right = { sha256: sha256(Buffer.from("hello")), size: 5 }
  const pass = (expects: Parameters<typeof checkedContent>[0], text = "hello") =>
    new Response(new Blob([text]).stream().pipeThrough(checkedContent(expects))).text()

  it("passes if size and hash are right", async () => {
    expect(await pass({ ...right, most: 5 })).toBe("hello")
    expect(await pass({ sha256: right.sha256 })).toBe("hello")
  })

  it("fails otherwise", async () => {
    await expect(pass(right, "jello")).rejects.toThrow("SHA-256")
    await expect(pass({ ...right, size: 6 })).rejects.toThrow("5 bytes instead of 6")
    await expect(pass({ ...right, size: 4 })).rejects.toMatchObject({ code: "invalid" })
    await expect(pass({ ...right, most: 4 })).rejects.toMatchObject({ code: "too_large" })
  })

  it("stops reading once there is too much", async () => {
    let sent = 0
    const endless = new ReadableStream<Uint8Array>({ pull: (to) => to.enqueue(new Uint8Array(++sent && 1000)) })
    await expect(new Response(endless.pipeThrough(checkedContent({ most: 5000 }))).text()).rejects.toThrow("5000")
    expect(sent).toBeLessThan(20)
  })
})

describe("types", () => {
  it("follow from the name", () => {
    const names = ["a/index.HTML", "a.html/b", "a.html.png", "html", "app.js"]
    const nothing = "application/octet-stream"
    expect(names.map(mediaTypeOf)).toEqual(["text/html", nothing, "image/png", nothing, "text/javascript"])
  })

  it("lead to a kind", () => {
    const types = ["text/html", "image/svg+xml", "image/png", "model/gltf-binary", "text/csv", "application/zip", "x"]
    expect(types.map(kindOf)).toEqual(["html", "html", "image", "model", "table", "file", "file"])
  })
})
