import { ArtifactError, type ErrorCode } from "../../errors.ts"
import { sha256 } from "../../format/sha256.ts"
import { partOf } from "../../range.ts"
import type { OpenFile } from "../reading.ts"
import { withoutEmails, type Others } from "./others.ts"

/** Whatever is opened from here in a browser must not run as a page of the home. */
const SAFE = {
  "cache-control": "private, no-cache",
  "content-security-policy": "default-src 'none'; frame-ancestors 'none'; sandbox",
  "x-content-type-options": "nosniff",
  "referrer-policy": "no-referrer",
}

export const STATUS: Record<ErrorCode, number> = {
  invalid: 400,
  not_signed_in: 401,
  not_allowed: 403,
  not_found: 404,
  conflict: 409,
  missing_files: 409,
  gone: 410,
  too_large: 413,
  invalid_range: 416,
  rate_limited: 429,
  internal: 500,
}

export function json(value: unknown, status = 200, headers: Record<string, string> = {}): Response {
  const all = { ...SAFE, "content-type": "application/json", ...headers }
  return new Response(JSON.stringify(value), { status, headers: all })
}

export const empty = (): Response => new Response(null, { status: 204, headers: SAFE })

export function problem(error: ArtifactError, others: Others, artifactId: string | undefined): Response {
  const { code, details } = error
  const { retryAfterSeconds, sha256: missing, current, updatedBy } = details
  const status = STATUS[code]
  const body = {
    status,
    code,
    detail: withoutEmails(error.message),
    ...(missing && { sha256: missing }),
    ...(current !== undefined && { current }),
    // Without the artifact, there is no ID that others may see.
    ...(updatedBy && artifactId !== undefined && { updatedBy: others.by(artifactId, updatedBy) }),
  }
  const retry = code === "rate_limited" ? { "retry-after": String(Math.max(1, Math.ceil(retryAfterSeconds ?? 60))) } : {}
  return json(body, status, { "content-type": "application/problem+json", ...retry })
}

function isKnown(request: Request, tag: string): boolean {
  const known = request.headers.get("if-none-match")
  return known !== null && known.split(",").some((one) => ["*", tag].includes(one.trim().replace(/^W\//, "")))
}

const unchanged = (tag: string) => new Response(null, { status: 304, headers: { ...SAFE, etag: tag } })

/** The tag is made from the whole answer, so it also changes with the access. */
export function taggedJson(request: Request, value: unknown): Response {
  const tag = `"${sha256(new TextEncoder().encode(JSON.stringify(value)))}"`
  return isKnown(request, tag) ? unchanged(tag) : json(value, 200, { etag: tag })
}

export function manifestAnswer(request: Request, id: string, bytes: Uint8Array): Response {
  const tag = `"${id}"`
  if (isKnown(request, tag)) return unchanged(tag)
  const headers = { ...SAFE, "content-type": "application/json", "content-length": String(bytes.length), etag: tag }
  return new Response(new Uint8Array(bytes), { headers })
}

export async function fileAnswer(request: Request, file: OpenFile): Promise<Response> {
  const tag = `"${file.sha256}"`
  if (isKnown(request, tag)) return unchanged(tag)
  const headers = new Headers({
    ...SAFE,
    "accept-ranges": "bytes",
    "content-disposition": "attachment",
    "content-type": "application/octet-stream",
    etag: tag,
  })
  const condition = request.headers.get("if-range")
  const range = condition === null || condition === tag ? request.headers.get("range") : null
  const part = partOf(range, file.size)
  if (part === "outside") {
    const refusal = { status: STATUS.invalid_range, code: "invalid_range", detail: `The file has ${file.size} bytes.` }
    return json(refusal, refusal.status, {
      "content-type": "application/problem+json",
      "content-range": `bytes */${file.size}`,
    })
  }
  headers.set("content-length", String(part ? part.length : file.size))
  if (part) headers.set("content-range", `bytes ${part.offset}-${part.offset + part.length - 1}/${file.size}`)
  const body = request.method === "HEAD" ? null : await file.read(part ?? undefined)
  return new Response(body, { status: part ? 206 : 200, headers })
}
