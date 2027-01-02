import { describe, expect, it, vi } from "vitest"
import { pageLink, takeLink } from "./links"

const LINK = "huxflux://pair?relay=https%3A%2F%2Frelay.example%2F&hub=ab12&key=k&code=ABCD-EFGH"

function open(address: string) {
  const replaceState = vi.fn()
  return { taken: takeLink(new URL(address), { state: 7, replaceState }), replaceState }
}

describe("links", () => {
  it("are found in the address of a page and removed from it", () => {
    const { taken, replaceState } = open(pageLink("https://app.example/start?a=1", LINK))
    expect(taken).toBe(LINK)
    expect(replaceState).toHaveBeenCalledWith(7, "", "/start?a=1")
  })

  it("are found when a program encoded them again", () => {
    expect(open(`https://app.example/#${encodeURIComponent(LINK)}`).taken).toBe(LINK)
  })

  it("never reach the server", () => {
    const address = new URL(pageLink("https://app.example/", LINK))
    expect(address.pathname + address.search).toBe("/")
  })

  it("leave other addresses alone", () => {
    for (const other of ["https://app.example/", "https://app.example/#settings"]) {
      const { taken, replaceState } = open(other)
      expect(taken).toBeNull()
      expect(replaceState).not.toHaveBeenCalled()
    }
  })
})
