import { expect, test, vi } from "vitest"

import { EditingConnection } from "./connect.ts"
import type { ArtifactEditor } from "./editor.ts"
import type { Command } from "./messages.ts"

const refusal = (status: number, code: string) => new Response(JSON.stringify({ error: { code, message: "No." } }), { status })

/** What the editor hears when the hub answers like this. */
async function hears(answer: () => Response | Promise<Response>, act: (connection: EditingConnection) => void): Promise<[Command[], string[]]> {
  const heard: Command[] = []
  const asked: string[] = []
  const ask = async (url: RequestInfo | URL) => {
    asked.push(String(url))
    return answer()
  }
  const editor = { do: (command: Command) => void heard.push(command) } as unknown as ArtifactEditor
  act(new EditingConnection({ url: "/editing", fetch: ask }, () => editor))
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
  const open = (connection: EditingConnection) => connection.hear({ type: "connect", query: { document: "a b", editor: undefined } })
  const [heard, asked] = await hears(() => new Response(stream()), open)
  expect(heard).toEqual([
    { type: "open", data: { document: "gr\u00f6\u00dfer" } },
    { type: "news", data: { type: "saved", version: 2 } },
    { type: "offline", code: undefined },
  ])
  expect(asked).toEqual(["/editing?document=a+b"])
})

test("the editor hears why the hub refused", async () => {
  const open = (connection: EditingConnection) => connection.hear({ type: "connect", query: {} })
  const send = (connection: EditingConnection) => connection.hear({ type: "send", id: 3, to: "changes", body: {} })
  expect((await hears(() => refusal(403, "not_allowed"), open))[0]).toEqual([{ type: "offline", code: "not_allowed" }])
  expect((await hears(() => refusal(429, "too_fast"), send))[0]).toEqual([{ type: "answer", id: 3, code: "too_fast" }])
  expect((await hears(() => new Response(null, { status: 204 }), send))[0]).toEqual([{ type: "answer", id: 3, code: undefined }])
  const gone = () => Promise.reject(new TypeError("no network"))
  expect((await hears(gone, send))[0]).toEqual([{ type: "answer", id: 3, code: "no_connection" }])
  expect((await hears(() => new Response("<html>", { status: 502 }), open))[0]).toEqual([{ type: "offline", code: "no_connection" }])
})

test("what was kept is sent before the editor begins, and forgotten", async () => {
  const unsent = { document: "doc", editor: "7", changes: "{}", words: "Late words" }
  const all = new Map<string, string>()
  const storage = {
    getItem: (name: string) => all.get(name) ?? null,
    setItem: (name: string, value: string) => void all.set(name, value),
    removeItem: (name: string) => void all.delete(name),
  }
  const keep = (connection: EditingConnection) => connection.hear({ type: "keep", unsent })
  const connect = (connection: EditingConnection) => connection.hear({ type: "connect", query: {} })
  let document = "doc"
  let posted: Response = refusal(503, "internal")
  const asked: string[] = []
  const lost: string[] = []
  const ask = async (url: RequestInfo | URL, init?: RequestInit) => {
    asked.push(`${init?.method ?? "GET"} ${String(url)}`)
    if (init?.method === "POST") return posted.clone()
    return new Response(`event: open\ndata: {"document":"${document}","editor":"7"}\n\n`)
  }
  const visit = async (act: (connection: EditingConnection) => void) => {
    const heard: Command[] = []
    const editor = { do: (command: Command) => void heard.push(command) } as unknown as ArtifactEditor
    const connection = new EditingConnection({ url: "/editing", fetch: ask, storage, lost: (words) => lost.push(words) }, () => editor)
    act(connection)
    await vi.waitFor(() => expect(heard.at(-1)?.type).toBe("offline"))
    connection.end()
    return asked.splice(0)
  }
  // Its own editor still has it.
  expect(await visit((connection) => (keep(connection), connect(connection)))).toEqual(["GET /editing?"])
  const again = ["GET /editing?document=doc&editor=7", "POST /editing/changes", "GET /editing?"]
  expect(await visit(connect)).toEqual(again)
  for (const answer of [refusal(401, "unauthorized"), refusal(429, "too_fast")]) {
    posted = answer
    expect(await visit(connect)).toEqual(again)
  }
  expect(all.size).toBe(1)
  posted = new Response(null, { status: 204 })
  expect(await visit(connect)).toEqual(again)
  expect(await visit(connect)).toEqual(["GET /editing?"])
  expect([all.size, lost]).toEqual([0, []])

  await visit((connection) => (keep(connection), connect(connection)))
  document = "another"
  expect(await visit(connect)).toEqual(["GET /editing?document=doc&editor=7", "GET /editing?"])
  expect([all.size, lost]).toEqual([0, ["Late words"]])
})
