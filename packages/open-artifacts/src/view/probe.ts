import { fileHeaders } from "./headers.ts"
import { outerPage } from "./outer.ts"
import { PROBED } from "./scripts.ts"

const SAY = `const say = (found) => parent.postMessage({ type: "${PROBED}", found }, "*")`
const PAGE = `<!doctype html><script>${SAY}
const attempt = (work) => { try { work(); return "worked" } catch (error) { return error.name } }
const load = (url) => fetch(url).then(({ ok }) => ok ? "worked" : "failed", () => "refused")
let refusals = 0
addEventListener("securitypolicyviolation", ({ effectiveDirective }) => effectiveDirective === "connect-src" && refusals++)
// Connects this page to itself, which needs no server.
async function connect(opened) {
  const [one, other] = [new RTCPeerConnection(), new RTCPeerConnection()]
  one.onicecandidate = ({ candidate }) => candidate && other.addIceCandidate(candidate)
  other.onicecandidate = ({ candidate }) => candidate && one.addIceCandidate(candidate)
  one.createDataChannel("x").onopen = opened
  await one.setLocalDescription(await one.createOffer())
  await other.setRemoteDescription(one.localDescription)
  await other.setLocalDescription(await other.createAnswer())
  await one.setRemoteDescription(other.localDescription)
}
void (async () => {
  const storage = attempt(() => localStorage.length), above = attempt(() => top.document.title)
  const own = await load("own.txt"), outside = await load("../outside.txt")
  await new Promise((resolve) => setTimeout(resolve, 100))
  await connect(() => say({ step: "connected" })).catch(() => 0)
  say({ step: "tried", origin: self.origin, storage, above, own, outside, refusals })
})()</script>`
const STRICT = `<!doctype html><script>${SAY}
fetch("own.txt").then(() => "worked", () => "refused").then((own) => {
  say({ step: "strict", own })
  setTimeout(() => (location = "../outside.txt"), 100)
})</script>`

/**
 * Answers for the probe that `canShowPages` opens. Serve it without a sign-in, at a folder of its own on the host that
 * also has the pages, such as `https://view.example.com/probe/`. `path` is what comes behind that folder.
 */
export function probeFile(path: string, folder: string): Response {
  const files = `${folder}files/`
  const headers = { ...fileHeaders({ folder: files }), "content-type": "text/html; charset=utf-8" }
  switch (path) {
    case "":
    case "strict": {
      const page = outerPage({ entry: path === "" ? "page.html" : "strict.html" }, { folder: files })
      return new Response(page.html, { headers: page.headers })
    }
    case "files/page.html":
      return new Response(PAGE, { headers })
    case "files/strict.html":
      // Allows nothing. So if this page still gets its file, the browser doesn't know this header.
      return new Response(STRICT, { headers: { ...headers, "connection-allowlist": "()" } })
    // Only the rules for pages keep the first one from them.
    case "outside.txt":
    case "files/own.txt":
      return new Response("x", { headers: { ...headers, "content-type": "text/plain" } })
    default:
      return new Response(null, { status: 404, headers })
  }
}
