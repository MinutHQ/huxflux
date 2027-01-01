/** The hub says something every 15 seconds. Without that, a connection that is gone can look fine for minutes. */
const SILENT_MS = 40_000

export interface ServerEvent {
  name: string
  data: string
}

/** Reads Server-Sent Events until the stream ends, is silent for too long, or `signal` is aborted. */
export async function* eventsOf(body: ReadableStream<Uint8Array>, signal: AbortSignal): AsyncGenerator<ServerEvent> {
  const reader = body.pipeThrough(new TextDecoderStream() as ReadableWritablePair<string, Uint8Array>).getReader()
  let rest = ""
  for (;;) {
    let silence: ReturnType<typeof setTimeout> | undefined
    const silent = new Promise<{ done: true; value: undefined }>((resolve) => {
      silence = setTimeout(() => resolve({ done: true, value: undefined }), SILENT_MS)
    })
    const { done, value } = await Promise.race([reader.read(), silent]).finally(() => clearTimeout(silence))
    if (done || signal.aborted) return
    const parts = (rest + value).split("\n\n")
    rest = parts.pop() ?? ""
    for (const part of parts) {
      const event = read(part)
      if (event) yield event
    }
  }
}

function read(part: string): ServerEvent | null {
  const lines = part.split("\n")
  const all = (name: string) => lines.filter((line) => line.startsWith(`${name}:`)).map((line) => line.slice(name.length + 1).trimStart())
  const data = all("data").join("\n")
  return data === "" ? null : { name: all("event")[0] ?? "", data }
}
