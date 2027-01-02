import { LoroDoc } from "loro-crdt/base64"
import { expect, test } from "vitest"

import { Places } from "./places.ts"
import { cleanText, linkTarget, safeUrl } from "./safe.ts"

function places(text: string): Places {
  const doc = new LoroDoc()
  doc.getText("text").insert(0, text)
  return new Places(doc.getText("text"))
}

test.each(["", "a\nb\n", "a\r\nb\r\n", "\r\n\r\n", "\ufeff", "\ufeffa\r\nb", "a\r\nb\nc\rd\r\n\r\r\n", "\u{1f97e}\r\n\u{1f97e}"])("%j has the same places", (text) => {
  const found = places(text)
  const shown = text.replace("\ufeff", "").replaceAll("\r\n", "\n")
  expect(found.shown).toBe(shown)
  for (let at = 0; at <= shown.length; at += 1) {
    const inFile = found.toFile(at)
    expect(text.slice(0, inFile).replace("\ufeff", "").replaceAll("\r\n", "\n")).toBe(shown.slice(0, at))
    expect(found.toShown(inFile)).toBe(at)
  }
})

test("new lines are like those of the file", () => {
  expect(places("a\r\nb\nc").added).toBe("\r\n")
  expect(places("a\nb\r\nc").added).toBe("\n")
  expect(places("a").added).toBe("\n")
})

test("only what the hub takes and what runs nothing gets in", () => {
  expect(cleanText("a\0b\ud800\u{1f97e}")).toBe("ab\ufffd\u{1f97e}")
  expect(safeUrl(" https://a.b/c d ")).toBe("https://a.b/c%20d")
  expect(safeUrl("other.md#part")).toBe("other.md#part")
  for (const url of ["javascript:x", "JAVA\tSCRIPT:x", "\u0001javascript:x", "data:x", "", "  "]) expect(safeUrl(url)).toBeNull()
  expect(linkTarget("https://a.b/(c)>")).toBe("<https://a.b/(c)%3E>")
})
