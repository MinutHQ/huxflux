import { ConnectionError } from "./errors.ts"

/** Your `fetch`, or another function with the same first two arguments. */
export type Fetch = (address: string, init: RequestInit) => Promise<Response>

const NO_TRACES = { redirect: "manual", credentials: "omit", referrerPolicy: "no-referrer", cache: "no-store" } as const

export const isRedirect = ({ status, type }: Response): boolean =>
  type === "opaqueredirect" || (status >= 300 && status < 400 && status !== 304)

/** Never follows a redirect, and never sends cookies. */
export async function ask(fetch: Fetch, address: URL, init: RequestInit): Promise<Response> {
  try {
    return await fetch(address.href, { ...init, ...NO_TRACES })
  } catch (error) {
    if (init.signal?.aborted && !isTimeout(init.signal.reason)) throw error
    throw new ConnectionError("unreachable", `${address.host} doesn't answer.`, { cause: error })
  }
}

const isTimeout = (reason: unknown) => reason instanceof DOMException && reason.name === "TimeoutError"

/** Stops reading as soon as it's too much, whatever the server says about the size. */
export async function bytesOf(response: Response, most: number): Promise<Uint8Array> {
  const chunks: Uint8Array<ArrayBuffer>[] = []
  let size = 0
  const reader = response.body?.getReader()
  try {
    for (let next = await reader?.read(); next && !next.done; next = await reader?.read()) {
      size += next.value.length
      if (size > most) throw new ConnectionError("wrong_answer", `The server's answer has more than ${most} bytes.`)
      chunks.push(new Uint8Array(next.value))
    }
  } catch (error) {
    await reader?.cancel().catch(() => undefined)
    if (error instanceof ConnectionError) throw error
    throw new ConnectionError("unreachable", "The connection ended in the middle of an answer.", { cause: error })
  }
  const all = new Uint8Array(size)
  let at = 0
  for (const chunk of chunks) {
    all.set(chunk, at)
    at += chunk.length
  }
  return all
}

export function jsonOf(bytes: Uint8Array): unknown {
  try {
    return JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes))
  } catch {
    throw new ConnectionError("wrong_answer", "The server's answer isn't JSON.")
  }
}

/** For descriptions of servers. `null` if there is nothing at this address. */
export async function described(fetch: Fetch, address: URL, signal: AbortSignal = AbortSignal.timeout(30_000)): Promise<unknown> {
  const response = await ask(fetch, address, { method: "GET", headers: { accept: "application/json" }, signal })
  if (isRedirect(response)) throw new ConnectionError("redirected", `${address.host} sends to another address. Enter that one.`)
  if (response.status !== 200) {
    await response.body?.cancel().catch(() => undefined)
    if (response.status >= 500) throw new ConnectionError("unreachable", `${address.host} has a problem right now.`)
    return null
  }
  return jsonOf(await bytesOf(response, 1 << 20))
}
