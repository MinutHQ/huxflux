import type { Manifest, PackedFile } from "../format/manifest.ts"
import { contentType, fileHeaders, type Place } from "./headers.ts"
import { withInserted } from "./inserted.ts"
import { reporter } from "./scripts.ts"

export interface FilePart {
  offset: number
  length: number
}

export interface PageFileOptions extends Place {
  manifest: Pick<Manifest, "files">
  /** What comes behind the folder in the address, without `?` and with escapes such as `%20`. */
  path: string
  /** Only its method and its `Range` count. */
  request: Request
  /** Gets a file, or this part of it. `null` if it isn't there. */
  open(file: PackedFile, part?: FilePart): Promise<ReadableStream<Uint8Array> | null>
}

/** Answers a request for a file of a page. Check who is asking first, and never answer with a redirect. */
export async function pageFile(options: PageFileOptions): Promise<Response> {
  const { manifest, request, folder, open } = options
  const headers = new Headers(fileHeaders(options))
  if (request.method !== "GET" && request.method !== "HEAD") {
    headers.set("allow", "GET, HEAD")
    return new Response(null, { status: 405, headers })
  }
  const path = decoded(options.path)
  const file = manifest.files.find((known) => known.path === path)
  if (!file) return new Response(null, { status: 404, headers })
  headers.set("content-type", contentType(file.type))
  const isPage = /^text\/html$/i.test(file.type)
  const part = isPage ? null : partOf(request.headers.get("range"), file.size)
  if (part === "outside") {
    headers.set("content-range", `bytes */${file.size}`)
    return new Response(null, { status: 416, headers })
  }
  if (!isPage) {
    headers.set("accept-ranges", "bytes")
    headers.set("content-length", String(part ? part.length : file.size))
  }
  if (part) headers.set("content-range", `bytes ${part.offset}-${part.offset + part.length - 1}/${file.size}`)
  const status = part ? 206 : 200
  if (request.method === "HEAD") return new Response(null, { status, headers })
  const body = await open(file, part ?? undefined)
  if (!body) {
    for (const name of ["content-length", "content-range", "accept-ranges"]) headers.delete(name)
    return new Response(null, { status: 404, headers })
  }
  return new Response(isPage ? body.pipeThrough(withInserted(reporter(folder))) : body, { status, headers })
}

function decoded(path: string): string | null {
  try {
    return decodeURIComponent(path)
  } catch {
    return null
  }
}

/** `null` for the whole file, which is also a right answer to several parts at once. */
function partOf(range: string | null, size: number): FilePart | "outside" | null {
  const [, from = "", to = ""] = /^bytes=(\d*)-(\d*)$/i.exec(range ?? "") ?? []
  if (from === "" && to === "") return null
  if (from === "") {
    const length = Math.min(Number(to), size)
    return length === 0 ? "outside" : { offset: size - length, length }
  }
  const offset = Number(from)
  const last = to === "" ? size - 1 : Math.min(Number(to), size - 1)
  if (to !== "" && Number(to) < offset) return null
  return offset >= size ? "outside" : { offset, length: last - offset + 1 }
}
