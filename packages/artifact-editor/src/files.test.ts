import { expect, test } from "vitest"

import { ArtifactFiles, resolved } from "./files.ts"

test("a path is found as the page would find it, and never outside", () => {
  expect(resolved("index.html", "a b.png")).toBe("a b.png")
  expect(resolved("index.html", "./img/a%20b.png?x#y")).toBe("img/a b.png")
  expect(resolved("pages/deep/a.html", "../style.css")).toBe("pages/style.css")
  for (const wrong of ["", "/a.png", "../a.png", "x/../../a.png", "%E0%A4%A", "?a", "%2Fa"]) expect(resolved("index.html", wrong)).toBeNull()
})

test("only pictures, fonts and styles of this artifact are loaded", async () => {
  const asked: string[] = []
  const file = (path: string, type: string, size = 3) => ({ path, type, size, sha256: `hash-of-${path}` })
  const files = [file("a.png", "image/png"), file("x.js", "text/javascript"), file("big.png", "image/png", 20_000_000)]
  let isAway = true
  const loads = new ArtifactFiles("https://hub/v1/artifacts/art_1", "https://hub/v1/files/", (url) => {
    asked.push(url)
    if (isAway) return Promise.reject(new TypeError("no network"))
    return Promise.resolve(url.includes("/files/") ? new Response("abc") : Response.json({ entry: "index.html", files }))
  })
  await expect(loads.load(2, "a.png")).resolves.toBeNull()
  isAway = false
  expect(await loads.load(2, "a.png")).toBe(`data:image/png;base64,${btoa("abc")}`)
  for (const wrong of ["x.js", "big.png", "b.png", "https://elsewhere/a.png"]) expect(await loads.load(2, wrong)).toBeNull()
  const version = "https://hub/v1/artifacts/art_1/versions/2"
  expect(asked).toEqual([version, version, "https://hub/v1/files/hash-of-a.png"])
})
