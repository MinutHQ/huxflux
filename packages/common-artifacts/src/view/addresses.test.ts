import { expect, it } from "vitest"

import { checkedFolder, checkedHosts, encodedPath } from "./addresses.ts"

it("lets no address add a rule to a header", () => {
  for (const right of ["https://a.example/", "https://view.example:8443/s3_c-r~3.t/c/", "http://localhost:1/a/"]) {
    expect(checkedFolder(right)).toBe(right)
  }
  const wrong = [
    "", "/a/", "a.example/", "http://a.example/", "https://a.example", "https://a.example/a", "https://A.example/a/",
    "https://a.example/a;script-src/", "https://a.example/a,b/", "https://a.example/a b/", "https://a.example/a%3b/",
    "https://a.example/a/?/", "https://a.example/a/#/", "https://me:x@a.example/a/", "https://a.example/a/../b/",
    "https://a.example:443/a/", "https://*.example/a/", "https://*/", "https://[::1]/a/", "https://a.example/\n/",
    "https://a_b.example/", "https://é.example/", "data:text/html,/", "blob:https://a.example/", "https://a'b.example/",
  ]
  for (const address of wrong) expect(() => checkedFolder(address), address).toThrow("folder")
})

it("only takes hosts on the internet", () => {
  expect(checkedHosts(["api.example.com", "a-b.example:8443"])).toEqual([
    "https://api.example.com", "https://a-b.example:8443",
  ])
  const wrong = [
    "", "*", "*.example.com", "https://a.example", "a.example/b", "a.example;x", "a.example x", "a.example:", "a.example:0",
    "a.example:99999", "a.example:1:2", "localhost", "127.0.0.1", "10.1", "0x7f.1", "[::1]", "nas.local", "x.localhost",
    "a..example", "-a.example", "'self'", "A.example", 'a.example"', "a.example.", "metadata.google.internal",
  ]
  for (const host of wrong) expect(() => checkedHosts([host]), host).toThrow("isn't a host")
  expect(() => checkedHosts(Array.from({ length: 51 }, () => "a.example"))).toThrow("at most 50")
})

it("keeps a name inside of its attribute", () => {
  expect(encodedPath("a/b c.html")).toBe("a/b%20c.html")
  expect(encodedPath("\"'><script>é?#%")).toBe("%22%27%3E%3Cscript%3E%C3%A9%3F%23%25")
})
