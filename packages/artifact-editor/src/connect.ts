import type { ArtifactEditor } from "./editor"
import type { News, Opened, Report } from "./messages"

export interface HubAddress {
  /** Such as `/v1/artifacts/art_…/editing`, with the address of the hub in front if the page is from elsewhere. */
  url: string
  headers?: Record<string, string>
  /** For a relay, or an app with its own way to the hub. */
  fetch?: typeof fetch
}

/** The hub says something every 15 seconds. Without that, a connection that is gone can look fine for minutes. */
const SILENT_MS = 40_000

/** Carries the messages of an editor to a hub, for web pages. Apps do the same in their own language. */
export class HubConnection {
  private stream: AbortController | null = null
  private isEnded = false

  constructor(
    private hub: HubAddress,
    private editor: () => ArtifactEditor,
  ) {}

  /** Give it every report of the editor. */
  hear(report: Report): void {
    if (this.isEnded) return
    if (report.type === "connect") void this.open(report.query)
    else if (report.type === "send") void this.send(report.id, report.to, report.body)
    else if (report.type === "closed") this.stream?.abort()
  }

  private get fetch(): typeof fetch {
    return this.hub.fetch ?? fetch.bind(globalThis)
  }

  private async open(query: Record<string, string | undefined>): Promise<void> {
    this.stream?.abort()
    const stream = new AbortController()
    this.stream = stream
    const given = Object.entries(query).filter((pair): pair is [string, string] => pair[1] !== undefined)
    let code: string | undefined
    try {
      const url = `${this.hub.url}?${new URLSearchParams(given)}`
      const answer = await this.fetch(url, {
        headers: { ...this.hub.headers, accept: "text/event-stream" },
        signal: stream.signal,
      })
      if (answer.ok && answer.body) await this.read(answer.body, stream.signal)
      else code = await codeOf(answer)
    } catch {
      code = undefined
    }
    const isCurrent = this.stream === stream && !stream.signal.aborted && !this.isEnded
    stream.abort()
    if (isCurrent) this.editor().do({ type: "offline", code })
  }

  private async read(body: ReadableStream<Uint8Array>, signal: AbortSignal): Promise<void> {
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
      for (const part of parts) this.pass(part)
    }
  }

  private pass(part: string): void {
    const lines = part.split("\n")
    const all = (name: string) => lines.filter((line) => line.startsWith(`${name}:`)).map((line) => line.slice(name.length + 1).trimStart())
    const data = all("data").join("\n")
    const [event] = all("event")
    if (data === "") return
    if (event === "open") this.editor().do({ type: "open", data: JSON.parse(data) as Opened })
    else if (event === "news") this.editor().do({ type: "news", data: JSON.parse(data) as News })
  }

  private async send(id: number, to: string, body: unknown): Promise<void> {
    let code: string | undefined
    try {
      const answer = await this.fetch(`${this.hub.url}/${to}`, {
        method: "POST",
        headers: { ...this.hub.headers, "content-type": "application/json" },
        body: JSON.stringify(body),
      })
      if (!answer.ok) code = await codeOf(answer)
    } catch {
      code = "no_connection"
    }
    if (!this.isEnded) this.editor().do({ type: "answer", id, code })
  }

  end(): void {
    this.isEnded = true
    this.stream?.abort()
  }
}

async function codeOf(answer: Response): Promise<string> {
  const body = (await answer.json().catch(() => null)) as { error?: { code?: unknown } } | null
  const code = body?.error?.code
  return typeof code === "string" ? code : "no_connection"
}
