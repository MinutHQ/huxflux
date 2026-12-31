const FIRST = 8192
/** Everything before this has to stay first, or the browser shows the page in another way. */
const START = /^(?:\xEF\xBB\xBF)?(?:(?:\s|<!--[\s\S]*?-->)*<!doctype[^>]*>)?/i

/** Puts something at the start of a page, behind its doctype. */
export function withInserted(text: string): TransformStream<Uint8Array, Uint8Array> {
  const added = new TextEncoder().encode(text)
  let first: Uint8Array | null = new Uint8Array()
  const release = (controller: TransformStreamDefaultController<Uint8Array>, bytes: Uint8Array) => {
    const [start = ""] = START.exec(String.fromCharCode(...bytes.subarray(0, FIRST))) ?? []
    controller.enqueue(joined(bytes.subarray(0, start.length), added, bytes.subarray(start.length)))
    first = null
  }
  return new TransformStream({
    transform(chunk, controller) {
      if (!first) return controller.enqueue(chunk)
      first = joined(first, chunk)
      if (first.length >= FIRST) release(controller, first)
    },
    flush(controller) {
      if (first) release(controller, first)
    },
  })
}

function joined(...parts: Uint8Array[]): Uint8Array {
  const all = new Uint8Array(parts.reduce((size, part) => size + part.length, 0))
  let at = 0
  for (const part of parts) {
    all.set(part, at)
    at += part.length
  }
  return all
}
