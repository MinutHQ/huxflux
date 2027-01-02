import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http"
import type { AddressInfo } from "node:net"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"

type Handler = (request: Request) => Promise<Response>

// The same as in the README.
async function answer(handler: Handler, from: IncomingMessage, to: ServerResponse): Promise<void> {
  const { method = "GET", headers } = from
  const hasBody = method !== "GET" && method !== "HEAD"
  const request = new Request(`http://localhost${from.url}`, {
    method,
    headers: headers as Record<string, string>,
    ...(hasBody && { body: Readable.toWeb(from) as ReadableStream, duplex: "half" }),
  })
  const response = await handler(request)
  to.writeHead(response.status, Object.fromEntries(response.headers))
  if (response.body) await pipeline(Readable.fromWeb(response.body as Parameters<typeof Readable.fromWeb>[0]), to)
  else to.end()
}

/** A real server on this computer, for a test. */
export async function listen(handler: Handler): Promise<{ server: Server; address: string }> {
  const server = createServer((from, to) => void answer(handler, from, to).catch(() => to.destroy()))
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
  return { server, address: `http://127.0.0.1:${(server.address() as AddressInfo).port}` }
}
