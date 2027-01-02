import { Drafts, type DraftStorage } from "./drafts.ts"
import type { ArtifactEditor } from "./editor.ts"
import { eventsOf } from "./events.ts"
import { ArtifactFiles } from "./files.ts"
import type { News, Opened, Report, Unsent, Version } from "./messages.ts"

export interface EditingAddress {
  /** Such as `/v1/artifacts/art_…/editing`, with the address of the hub in front if the page is from elsewhere. */
  url: string
  headers?: Record<string, string>
  /** What comes before the hash of a file, such as `/v1/files/`. If it is missing, `files/` beside `editing`. */
  files?: string
  /** For a relay, or an app with its own way to the hub. */
  fetch?: typeof fetch
  /** Keeps what couldn't be sent, and sends it when the page is opened again. It isn't encrypted there. */
  storage?: DraftStorage
  /** What was kept can't be sent any more, and is forgotten. Offer the user these words. */
  lost?: (words: string) => void
}

/** Signing in, waiting or trying again helps. */
const canPass = (status: number, code: string) => status >= 500 || [401, 408, 429].includes(status) || code === "not_open"

/** Carries the messages of an editor to a hub, for web pages. Apps do the same in their own language. */
export class EditingConnection {
  private stream: AbortController | null = null
  private isEnded = false
  private drafts: Drafts | null
  private files: ArtifactFiles
  private version: Version = ""

  constructor(
    private hub: EditingAddress,
    private editor: () => ArtifactEditor,
  ) {
    this.drafts = hub.storage ? new Drafts(hub.storage, hub.url) : null
    const artifact = hub.url.replace(/\/editing$/, "")
    const ask = (url: string) => this.fetch(url, { headers: hub.headers ?? {} })
    this.files = new ArtifactFiles(artifact, hub.files ?? `${artifact}/files/`, ask)
  }

  /** Give it every report of the editor. */
  hear(report: Report): void {
    if (report.type === "keep") this.drafts?.keep(report.unsent)
    else if (report.type === "kept") this.drafts?.forgetOwn()
    if (this.isEnded) return
    if (report.type === "connect") void this.open(report.query)
    else if (report.type === "send") void this.send(report.id, report.to, report.body)
    else if (report.type === "load") void this.load(report.path)
    else if (report.type === "closed") this.stream?.abort()
  }

  private get fetch(): typeof fetch {
    return this.hub.fetch ?? fetch.bind(globalThis)
  }

  private async open(query: Record<string, string | undefined>): Promise<void> {
    this.stream?.abort()
    const stream = new AbortController()
    this.stream = stream
    let code: string | undefined
    try {
      // First, so that the editor begins with them.
      await this.drafts?.eachLeft((unsent) => this.sendLeft(unsent))
      if (stream.signal.aborted) return
      const answer = await this.start(query, stream.signal)
      if (answer.ok && answer.body) for await (const { name, data } of eventsOf(answer.body, stream.signal)) this.pass(name, data)
      else code = await codeOf(answer)
    } catch {
      code = undefined
    }
    const isCurrent = this.stream === stream && !stream.signal.aborted && !this.isEnded
    stream.abort()
    if (isCurrent) this.editor().do({ type: "offline", code })
  }

  private start(query: Record<string, string | undefined>, signal: AbortSignal): Promise<Response> {
    const given = Object.entries(query).filter((pair): pair is [string, string] => pair[1] !== undefined)
    const headers = { ...this.hub.headers, accept: "text/event-stream" }
    return this.fetch(`${this.hub.url}?${new URLSearchParams(given)}`, { headers, signal })
  }

  /** Sends what an earlier editor wrote, in its name. Returns whether it can be forgotten. */
  private async sendLeft({ document, editor, changes, words }: Unsent): Promise<boolean> {
    const stream = new AbortController()
    try {
      let answer = await this.start({ document, editor }, stream.signal)
      if (answer.ok && answer.body) {
        const first = (await eventsOf(answer.body, stream.signal).next()).value as { data: string } | undefined
        if (!first) return false
        const opened = JSON.parse(first.data) as Opened
        const isSame = opened.document === document && opened.editor === editor
        answer = isSame ? await this.post("changes", { document, editor, changes }) : new Response(null, { status: 410 })
      }
      if (answer.ok) return true
      if (canPass(answer.status, await codeOf(answer))) return false
      this.hub.lost?.(words)
      return true
    } catch {
      return false
    } finally {
      stream.abort()
    }
  }

  private async load(path: string): Promise<void> {
    const url = await this.files.load(this.version, path).catch(() => null)
    if (!this.isEnded) this.editor().do({ type: "loaded", path, url })
  }

  private pass(name: string, data: string): void {
    if (name === "open") {
      const opened = JSON.parse(data) as Opened
      this.version = opened.version
      this.editor().do({ type: "open", data: opened })
    } else if (name === "news") {
      const news = JSON.parse(data) as News
      if (news.type === "saved") this.version = news.version
      this.editor().do({ type: "news", data: news })
    }
  }

  private async send(id: number, to: string, body: unknown): Promise<void> {
    const code = await this.post(to, body).then(
      (answer) => (answer.ok ? undefined : codeOf(answer)),
      () => "no_connection",
    )
    if (!this.isEnded) this.editor().do({ type: "answer", id, code })
  }

  private post(to: string, body: unknown): Promise<Response> {
    const headers = { ...this.hub.headers, "content-type": "application/json" }
    return this.fetch(`${this.hub.url}/${to}`, { method: "POST", headers, body: JSON.stringify(body) })
  }

  end(): void {
    this.isEnded = true
    this.stream?.abort()
    this.drafts?.end()
  }
}

async function codeOf(answer: Response): Promise<string> {
  const body = (await answer.json().catch(() => null)) as { error?: { code?: unknown } } | null
  const code = body?.error?.code
  return typeof code === "string" ? code : "no_connection"
}
