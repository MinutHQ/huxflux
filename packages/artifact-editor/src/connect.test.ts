import { expect, test, vi } from "vitest"

import { HubConnection } from "./connect"
import type { ArtifactEditor } from "./editor"
import type { Command } from "./messages"

const refusal = (status: number, code: string) => new Response(JSON.stringify({ error: { code, message: "No." } }), { status })

/** What the editor hears when the hub answers like this. */
async function hears(answer: () => Response | Promise<Response>, act: (connection: HubConnection) => void): Promise<[Command[], string[]]> {
  const heard: Command[] = []
  const asked: string[] = []
  const ask = async (url: RequestInfo | URL) => {
    asked.push(String(url))
    return answer()
  }
  const editor = { do: (command: Command) => void heard.push(command) } as unknown as ArtifactEditor
  act(new HubConnection({ url: "/editing", fetch: ask }, () => editor))
  await vi.waitFor(() => expect(heard.at(-1)?.type).toMatch(/offline|answer/))
  return [heard, asked]
}

test("events arrive in order, wherever they are cut", async () => {
  const text = 'event: open\ndata: {"document":"gr\u00f6\u00dfer"}\n\n: still here\n\nevent: news\ndata: {"type":"saved","version":2}\n\nevent: later\ndata: 1\n\n'
  const bytes = new TextEncoder().encode(text)
  const stream = () =>
    new ReadableStream<Uint8Array>({
      start(all) {
        for (let at = 0; at < bytes.length; at += 7) all.enqueue(bytes.slice(at, at + 7))
        all.close()
      },
    })
  const open = (connection: HubConnection) => connection.hear({ type: "connect", query: { document: "a b", editor: undefined } })
  const [heard, asked] = await hears(() => new Response(stream()), open)
  expect(heard).toEqual([
    { type: "open", data: { document: "gr\u00f6\u00dfer" } },
    { type: "news", data: { type: "saved", version: 2 } },
    { type: "offline", code: undefined },
  ])
  expect(asked).toEqual(["/editing?document=a+b"])
})

test("the editor hears why the hub refused", async () => {
  const open = (connection: HubConnection) => connection.hear({ type: "connect", query: {} })
  const send = (connection: HubConnection) => connection.hear({ type: "send", id: 3, to: "changes", body: {} })
  expect((await hears(() => refusal(403, "not_allowed"), open))[0]).toEqual([{ type: "offline", code: "not_allowed" }])
  expect((await hears(() => refusal(429, "too_fast"), send))[0]).toEqual([{ type: "answer", id: 3, code: "too_fast" }])
  expect((await hears(() => new Response(null, { status: 204 }), send))[0]).toEqual([{ type: "answer", id: 3, code: undefined }])
  const gone = () => Promise.reject(new TypeError("no network"))
  expect((await hears(gone, send))[0]).toEqual([{ type: "answer", id: 3, code: "no_connection" }])
  expect((await hears(() => new Response("<html>", { status: 502 }), open))[0]).toEqual([{ type: "offline", code: "no_connection" }])
})
