import { execFileSync } from "node:child_process"
import { createHash, X509Certificate } from "node:crypto"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { createServer } from "node:https"
import type { AddressInfo } from "node:net"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { expect, it } from "vitest"

import { World } from "./world.ts"

const HOSTS = ["api.example.com", "other.example.com"]

/** A server that is two hosts on the internet for the browser. */
async function hosts() {
  const folder = mkdtempSync(join(tmpdir(), "common-artifacts-"))
  const [key, cert] = [join(folder, "key.pem"), join(folder, "cert.pem")]
  const names = ["-subj", "/CN=example.com", "-keyout", key, "-out", cert]
  execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", ...names], { stdio: "ignore" })
  const asked: string[] = []
  const server = createServer({ key: readFileSync(key), cert: readFileSync(cert) }, ({ headers, url }, response) => {
    asked.push(`${headers.host}${url}`)
    response.writeHead(200, { "access-control-allow-origin": "*" }).end("x")
  })
  const publicKey = new X509Certificate(readFileSync(cert)).publicKey.export({ type: "spki", format: "der" })
  const pin = createHash("sha256").update(publicKey).digest("base64")
  rmSync(folder, { recursive: true })
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
  return { server, asked, pin, port: (server.address() as AddressInfo).port }
}

it("lets a page reach a host that the person allowed, and no other", async () => {
  const { server, asked, pin, port } = await hosts()
  const rules = HOSTS.map((host) => `MAP ${host}:443 127.0.0.1:${port}`).join(",")
  // Otherwise the browser itself keeps a page on this computer from names that lead back to it.
  const off = "--disable-features=LocalNetworkAccessChecks"
  const trusted = `--ignore-certificate-errors-spki-list=${pin}`
  // These two names lead to this computer, so a proxy can't know them.
  const direct = [process.env.no_proxy, ...HOSTS].filter(Boolean).join(",")
  const env = { ...process.env, no_proxy: direct, NO_PROXY: direct }
  const world = await World.start({ args: [`--host-resolver-rules=${rules}`, trusted, off], env })
  const load = HOSTS.map((host) => `fetch("https://${host}/a").then((answer) => answer.status, () => "refused")`)
  const html = `<script>Promise.all([${load.join(",")}]).then((all) => console.info("found " + all))</script>`
  const address = await world.publish("page", { "index.html": html })
  const found = async () => {
    const page = await (await world.browser.newContext()).newPage()
    const said = page.waitForEvent("console", (message) => message.text().startsWith("found "))
    await page.goto(address)
    return (await said).text()
  }
  try {
    expect(await found()).toBe("found refused,refused")
    world.allowedHosts = ["api.example.com"]
    expect(await found()).toBe("found 200,refused")
    expect(asked).toEqual(["api.example.com/a"])
  } finally {
    await world.stop()
    server.close()
  }
})
