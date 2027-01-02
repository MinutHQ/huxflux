import type { ByteRange, FileStore } from "../server/files.ts"
import { same } from "./host-kit.ts"

const encoder = new TextEncoder()
const newFile = (scope = "acme") => ({ scope, key: crypto.randomUUID().replaceAll("-", "") })
const stream = (text: string) => new Blob([text]).stream()

async function textOf(content: ReadableStream<Uint8Array> | null): Promise<string | null> {
  return content && new Response(content as ReadableStream<Uint8Array<ArrayBuffer>>).text()
}

export const storage: Record<string, (files: FileStore) => Promise<void>> = {
  "the storage returns a whole file, a part, or nothing": async (files) => {
    const [file, other] = [newFile(), newFile()]
    await files.put(file, stream("hello"), 5)
    await files.put(other, stream("without a size"))
    const read = async (range?: ByteRange) => textOf(await files.get(file, range))
    same(await read(), "hello", "the whole file")
    same(await read({ offset: 1, length: 3 }), "ell", "a part")
    same(await textOf(await files.get(other)), "without a size", "a file without a size")
    same(await files.get({ ...file, scope: "other" }), null, "the same key in another scope")
    await files.delete(file)
    await files.delete(file)
    same(await files.get(file), null, "a deleted file")
  },

  "the storage keeps an empty file": async (files) => {
    const file = newFile()
    await files.put(file, new Blob([]).stream(), 0)
    same(await textOf(await files.get(file)), "", "an empty file")
  },

  "the storage fails if the stream does": async (files) => {
    for (const size of [undefined, 9]) {
      let isStarted = false
      const broken = new ReadableStream<Uint8Array>({
        pull(controller) {
          if (isStarted) return controller.error(new Error("wrong hash"))
          isStarted = true
          controller.enqueue(encoder.encode("abc"))
        },
      })
      const result = await files.put(newFile(), broken, size).then(() => "saved", () => "failed")
      same(result, "failed", "a stream that fails")
    }
  },
}
