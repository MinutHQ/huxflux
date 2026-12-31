import { readFileSync } from "node:fs"
import { expect, it } from "vitest"

import { apiAddress, elsewhere, entered, isPublicAddress } from "./address.ts"

const examples = JSON.parse(
  readFileSync(new URL("../../../../crates/commonartifacts/examples/addresses.json", import.meta.url), "utf8"),
) as Record<"entered" | "api" | "elsewhere", { right: string[] | [string, string][]; wrong: string[] }> &
  { networks: { public: string[]; private: string[] } }

const server = new URL("https://acme.com/")
const badAddress = expect.objectContaining({ why: "bad_address" })

it("reads addresses in the same way as the library for Rust", () => {
  const readers = { entered, api: (text: string) => apiAddress(server, text), elsewhere: (text: string) => elsewhere(server, text) }
  for (const name of ["entered", "api", "elsewhere"] as const) {
    const { right, wrong } = examples[name]
    for (const example of right) {
      const [text = "", expected = text] = typeof example === "string" ? [example] : example
      expect(readers[name](text).href, text).toBe(expected)
    }
    for (const text of wrong) expect(() => readers[name](text), text).toThrow(badAddress)
  }
})

it("knows which networks are private", () => {
  for (const ip of examples.networks.public) expect(isPublicAddress(ip), ip).toBe(true)
  for (const ip of [...examples.networks.private, "", "a", "1.2.3", "fe80::1%eth0"]) expect(isPublicAddress(ip), ip).toBe(false)
})

it("lets a server on this computer use others here", () => {
  const near = entered("http://localhost:1")
  expect(elsewhere(near, "http://localhost:2/a").href).toBe("http://localhost:2/a")
  expect(() => elsewhere(near, "https://192.168.1.2/a")).toThrow(badAddress)
  expect(() => entered("http://127.evil.example")).toThrow(badAddress)
})
