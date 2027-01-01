/** The few requests that the page for trying makes itself. */
export class Hub {
  readonly url: string
  readonly token: string

  constructor(url: string, token: string) {
    this.url = url
    this.token = token
  }

  async ask<Answer>(path: string, body?: unknown): Promise<Answer> {
    const init = body === undefined ? {} : { method: "POST", body: JSON.stringify(body) }
    const headers = { authorization: `Bearer ${this.token}`, "content-type": "application/json" }
    const answer = await fetch(this.url + path, { ...init, headers })
    if (!answer.ok) throw new Error(`${path}: ${answer.status} ${await answer.text()}`)
    return (answer.status === 204 ? undefined : await answer.json()) as Answer
  }

  /** As another app of the same user, with a name of its own. */
  async pair(name: string): Promise<Hub> {
    const { code } = await this.ask<{ code: string }>("/v1/pairing-codes", { device: "client" })
    const { token } = await this.ask<{ token: string }>("/v1/clients/pair", { code, name })
    return new Hub(this.url, token)
  }

  async until<Found>(look: () => Promise<Found | undefined>): Promise<Found> {
    for (let left = 150; left > 0; left -= 1) {
      const found = await look()
      if (found !== undefined) return found
      await new Promise((resolve) => setTimeout(resolve, 200))
    }
    throw new Error("the hub didn't do it in time")
  }
}

/** What the scripted agent of the example hub does when it gets this. */
export function publishing(files: Record<string, string>, more: Record<string, unknown>, pauseMs = 0): string {
  const escaped = (text: string) => text.replaceAll("\\", "\\\\").replaceAll("\n", "\\n")
  const writing = Object.entries(files).map(([path, text]) => `write ${path} ${escaped(text)}\n`)
  const wanted = JSON.stringify({ files: Object.keys(files), ...more })
  const pause = pauseMs > 0 ? `pause ${pauseMs}\n` : ""
  return `steps\n${writing.join("")}${pause}use publish_artifact ${wanted}\ntell Done.`
}
