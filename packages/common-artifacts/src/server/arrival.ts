import { ArtifactError } from "../errors.ts"
import { checkedContent, type Expected } from "../format/files.ts"

interface Watcher {
  chunk?(size: number): void
  end?(): void
  /** Returns the error that the reader gets. */
  error(error: unknown): unknown
}

function watched(source: ReadableStream<Uint8Array>, watcher: Watcher): ReadableStream<Uint8Array> {
  const reader = source.getReader()
  return new ReadableStream<Uint8Array>({
    async pull(controller) {
      try {
        const next = await reader.read()
        if (next.done) {
          watcher.end?.()
          return controller.close()
        }
        watcher.chunk?.(next.value.length)
        controller.enqueue(next.value)
      } catch (error) {
        controller.error(watcher.error(error))
      }
    },
    cancel: (reason) => reader.cancel(reason),
  })
}

/** A file on its way in. It knows how it ended, whatever the storage makes of it. */
export class Arrival {
  readonly body: ReadableStream<Uint8Array>
  size = 0
  /** Only if all of it was read, and it was the right one. */
  isComplete = false
  failure: unknown

  constructor(content: ReadableStream<Uint8Array>, expected: Expected) {
    const sent = watched(content, {
      error: (error) => error instanceof ArtifactError ? error : new ArtifactError("invalid", "The file ended too early."),
    })
    this.body = watched(sent.pipeThrough(checkedContent(expected)), {
      chunk: (size) => { this.size += size },
      end: () => { this.isComplete = true },
      error: (error) => (this.failure = error),
    })
  }
}
