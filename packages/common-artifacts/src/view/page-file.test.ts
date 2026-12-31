import { describe, expect, it } from "vitest"

import { outerPage, pageFile, type FilePart } from "./index.ts"

const folder = "https://view.example/key/c/"
const content: Record<string, string> = { "index.html": "<!doctype html><p>hi", "a b.mp4": "0123456789", "odd": "x" }
const types: Record<string, string> = { "index.html": "text/html", "a b.mp4": "video/mp4", odd: "text/html\r\nx: y" }
const files = Object.entries(content).map(([path, text]) => ({
  path, type: types[path] ?? "", size: text.length, sha256: "a".repeat(64),
}))

function get(path: string, init: RequestInit = {}, allowedHosts: string[] = [], isThere = true) {
  const open = async ({ path: name }: { path: string }, part?: FilePart) => {
    const text = content[name] ?? ""
    return isThere ? new Blob([part ? text.slice(part.offset, part.offset + part.length) : text]).stream() : null
  }
  return pageFile({ manifest: { files }, path, folder, allowedHosts, open, request: new Request(`${folder}x`, init) })
}

describe("a file of a page", () => {
  it("has the rules in every answer", async () => {
    const answers = [await get("index.html"), await get("none"), await get("%"), await get("odd", { method: "POST" })]
    expect(answers.map(({ status }) => status)).toEqual([200, 404, 404, 405])
    for (const { headers } of answers) {
      const policy = headers.get("content-security-policy") ?? ""
      expect(policy).toMatch(/^default-src 'none'; .*; sandbox allow-scripts$/)
      expect(policy).toContain(`connect-src data: blob: ${folder};`)
      expect(policy).not.toMatch(/'self'|allow-same-origin|\*/)
      expect(headers.get("connection-allowlist")).toBe("(response-origin)")
    }
  })

  it("opens only the hosts that the person allowed", async () => {
    const { headers } = await get("index.html", {}, ["api.example.com"])
    expect(headers.get("content-security-policy")).toContain(`connect-src data: blob: ${folder} https://api.example.com;`)
    expect(headers.get("connection-allowlist")).toBe('(response-origin "https://api.example.com")')
    await expect(get("index.html", {}, ["a.example; sandbox"])).rejects.toMatchObject({ code: "invalid" })
  })

  it("never has a type that a stranger made up", async () => {
    expect((await get("odd")).headers.get("content-type")).toBe("application/octet-stream")
    expect((await get("index.html")).headers.get("content-type")).toBe("text/html; charset=utf-8")
  })

  it("comes in parts, as videos need it", async () => {
    const part = async (range: string) => {
      const answer = await get("a%20b.mp4", { headers: { range } })
      return [answer.status, answer.headers.get("content-range"), answer.headers.get("content-length"), await answer.text()]
    }
    expect(await part("bytes=2-4")).toEqual([206, "bytes 2-4/10", "3", "234"])
    expect(await part("bytes=7-")).toEqual([206, "bytes 7-9/10", "3", "789"])
    expect(await part("bytes=-4")).toEqual([206, "bytes 6-9/10", "4", "6789"])
    expect(await part("bytes=8-99")).toEqual([206, "bytes 8-9/10", "2", "89"])
    expect(await part("bytes=10-")).toEqual([416, "bytes */10", null, ""])
    for (const whole of ["bytes=0-1,3-4", "bytes=4-2", "bytes=-", "items=0-1"]) {
      expect(await part(whole)).toEqual([200, null, "10", "0123456789"])
    }
    const head = await get("a%20b.mp4", { method: "HEAD" })
    expect([head.headers.get("content-length"), await head.text()]).toEqual(["10", ""])
    const lost = await get("a%20b.mp4", {}, [], false)
    expect([lost.status, lost.headers.get("content-length")]).toEqual([404, null])
  })

  it("reports from the start, but behind the doctype", async () => {
    expect(await (await get("index.html")).text()).toMatch(/^<!doctype html><script>.*<\/script><p>hi$/s)
  })
})

describe("the outer page", () => {
  it("opens the entry and lets it go nowhere else", () => {
    const { html, headers } = outerPage({ entry: "a/ä\"b.html" }, { folder, embedder: "https://app.example/x/" })
    expect(html).toContain(`<iframe sandbox="allow-scripts" src="${folder}a/%C3%A4%22b.html">`)
    const policy = headers["content-security-policy"]
    expect(policy).toContain(`frame-src ${folder};`)
    expect(policy).toContain("frame-ancestors https://app.example;")
    expect(policy).toMatch(/script-src 'sha256-[A-Za-z0-9+/]{43}=';/)
    expect(() => outerPage({ entry: "../x" }, { folder })).toThrow("entry: must not contain")
    expect(() => outerPage({ entry: "x" }, { folder: "https://a.example/;/" })).toThrow("folder")
  })
})
