import type { ByteRange, FileRef, FileStore } from "../server/files.ts"

const nameOf = (file: FileRef) => JSON.stringify([file.scope, file.key])

/** Keeps files in memory, for tests. */
export class MemoryFiles implements FileStore {
  readonly #files = new Map<string, Blob>()

  get count(): number {
    return this.#files.size
  }

  async put(file: FileRef, body: ReadableStream<Uint8Array>): Promise<void> {
    const chunks: Uint8Array<ArrayBuffer>[] = []
    for await (const chunk of body) chunks.push(new Uint8Array(chunk))
    this.#files.set(nameOf(file), new Blob(chunks))
  }

  async get(file: FileRef, range?: ByteRange): Promise<ReadableStream<Uint8Array> | null> {
    const content = this.#files.get(nameOf(file))
    if (!content) return null
    return (range ? content.slice(range.offset, range.offset + range.length) : content).stream()
  }

  async delete(file: FileRef): Promise<void> {
    this.#files.delete(nameOf(file))
  }
}
