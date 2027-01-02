import { expect, it } from "vitest"

import { withInserted } from "./inserted.ts"

const insert = async (text: string, chunk = 1000) => {
  const bytes = new TextEncoder().encode(text)
  let at = 0
  const source = new ReadableStream<Uint8Array>({
    pull(to) {
      if (at >= bytes.length) return to.close()
      to.enqueue(bytes.subarray(at, (at += chunk)))
    },
  })
  const answer = await new Response(source.pipeThrough(withInserted("|"))).arrayBuffer()
  return new TextDecoder("utf-8", { ignoreBOM: true }).decode(answer)
}

it("comes behind what has to stay first", async () => {
  expect(await insert("<!DOCTYPE html>\n<p>é")).toBe("<!DOCTYPE html>|\n<p>é")
  expect(await insert(" <!-- a > b --> <!doctype html><p>", 1)).toBe(" <!-- a > b --> <!doctype html>|<p>")
  expect(await insert("\ufeff<p>")).toBe("\ufeff|<p>")
  expect(await insert("<p><!doctype html>")).toBe("|<p><!doctype html>")
  expect(await insert("")).toBe("|")
})

it("changes nothing else of a large page", async () => {
  const large = `<!doctype html>${"é".repeat(20_000)}`
  expect(await insert(large, 777)).toBe(large.replace(">", ">|"))
})
