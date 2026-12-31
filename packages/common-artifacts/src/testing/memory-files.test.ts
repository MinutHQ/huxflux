import { expect, it } from "vitest"

import { MemoryFiles } from "./index.ts"

it("returns a whole file, a part, or nothing", async () => {
  const files = new MemoryFiles()
  const file = { scope: "acme", key: "a" }
  await files.put(file, new Blob(["hello"]).stream())
  const read = async (range?: { offset: number; length: number }) =>
    new Response(await files.get(file, range)).text()
  expect(await read()).toBe("hello")
  expect(await read({ offset: 1, length: 3 })).toBe("ell")
  expect(await files.get({ scope: "other", key: "a" })).toBeNull()
  await files.delete(file)
  await files.delete(file)
  expect(await files.get(file)).toBeNull()
})

it("keeps nothing of a stream that fails", async () => {
  const files = new MemoryFiles()
  const broken = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new Uint8Array(3))
      controller.error(new Error("wrong hash"))
    },
  })
  await expect(files.put({ scope: "acme", key: "a" }, broken)).rejects.toThrow("wrong hash")
  expect(files.count).toBe(0)
})
