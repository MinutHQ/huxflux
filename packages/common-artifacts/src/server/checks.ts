import { ArtifactError } from "../errors.ts"
import { readManifest, type SealedManifest } from "../format/manifest.ts"
import type { Place } from "./comment-store.ts"
import { checkManifestLimits, type Limits } from "../limits.ts"
import type { PageRequest } from "./store.ts"

const DEFAULT_PAGE = 50
const LARGEST_PAGE = 200
const LONGEST_ID = 512
const LONGEST_CURSOR = 4096

export const isHash = (text: string): boolean => /^[0-9a-f]{64}$/.test(text)

/** Some databases fail for text with control characters or half of a letter, so it never gets there. */
const isPlain = (text: string, longest: number): boolean =>
  text !== "" && text.length <= longest && !/[\p{Cc}\p{Cs}]/u.test(text)

export const isId = (text: string): boolean => isPlain(text, LONGEST_ID)

/** A copy of a text for a list, on one line. */
export const plainText = (text: string): string => text.replace(/[\p{Cc}\p{Cs}]+/gu, " ").trim()

export const notFound = (what: string) => new ArtifactError("not_found", `There is no such ${what}, or you can't see it.`)

export function checkedPage({ cursor, limit = DEFAULT_PAGE }: Partial<PageRequest>): PageRequest {
  if (!Number.isInteger(limit) || limit < 1) throw new ArtifactError("invalid", "limit: must be at least 1")
  if (cursor !== undefined && !isPlain(cursor, LONGEST_CURSOR)) {
    throw new ArtifactError("invalid", "cursor: must be the `next` of an earlier page")
  }
  return { limit: Math.min(limit, LARGEST_PAGE), ...(cursor !== undefined && { cursor }) }
}

/** Each once. */
export function checkedHashes(hashes: string[], limits: Limits): string[] {
  const all = [...new Set(hashes)]
  if (all.length > limits.files) throw new ArtifactError("too_large", `Ask for at most ${limits.files} files at once.`)
  const wrong = all.findIndex((hash) => !isHash(hash))
  if (wrong >= 0) throw new ArtifactError("invalid", "sha256: each must be 64 lowercase hexadecimal digits")
  return all
}

const LONGEST_COMMENT = 4000
const LONGEST_QUOTE = 1000

function checkedWords(text: unknown, longest: number, name: string): string {
  const refuse = (why: string) => new ArtifactError("invalid", `${name}: ${why}`)
  if (typeof text !== "string" || text.trim() === "") throw refuse("must be a text")
  if ([...text].length > longest) throw refuse(`must have at most ${longest} characters`)
  if (/[^\P{Cc}\n\r\t]|\p{Cs}/u.test(text)) throw refuse("has a character that can't be shown")
  return text
}

export const checkedText = (text: unknown): string => checkedWords(text, LONGEST_COMMENT, "text")

/** It can come from another system, so nothing is known about it. Only the fields of its type stay. */
export function checkedPlace(place: unknown): Place | undefined {
  if (place === undefined || place === null) return undefined
  const { type, text, x, y, width, height } = place as Record<string, unknown>
  if (type === "quote") return { type, text: checkedWords(text, LONGEST_QUOTE, "place.text") }
  if (type !== "area") throw new ArtifactError("invalid", 'place.type: must be "quote" or "area"')
  const area = { x, y, width, height } as { x: number; y: number; width: number; height: number }
  const isShare = (value: unknown) => typeof value === "number" && value >= 0 && value <= 1
  // Fractions such as 0.7 aren't exact, so a sum can be a little more than 1.
  const isInside = Object.values(area).every(isShare) && Math.max(area.x + area.width, area.y + area.height) < 1 + 1e-9
  if (isInside) return { type, ...area }
  throw new ArtifactError("invalid", "place: must be inside of the page, in shares from 0 to 1")
}

const DEEPEST = 100

function isTooDeep(value: unknown): boolean {
  let level: unknown[] = [value]
  for (let depth = 0; depth <= DEEPEST; depth++) {
    level = level.flatMap((one) => (typeof one === "object" && one !== null ? Object.values(one) : []))
    if (level.length === 0) return false
  }
  return true
}

/** Returns it as JSON. */
export function checkedValue(value: unknown, most: number): string {
  if (isTooDeep(value)) throw new ArtifactError("invalid", `value: must have at most ${DEEPEST} levels`)
  const written = JSON.stringify(value) as string | undefined
  if (written === undefined) throw new ArtifactError("invalid", "value: must be JSON")
  const size = new TextEncoder().encode(written).length
  if (size > most) throw new ArtifactError("too_large", `value: has ${size} bytes. At most ${most} are allowed.`)
  return written
}

export function checkedKey(key: string): string {
  if (/^[\x20-\x7e]{1,255}$/.test(key)) return key
  throw new ArtifactError("invalid", "The idempotency key must have 1 to 255 characters, all of them ASCII.")
}

export function checkedManifest(source: Uint8Array | string, limits: Limits): SealedManifest {
  // Before anything else, so that nobody can keep the parser busy.
  if (source.length > limits.manifestBytes) {
    throw new ArtifactError("too_large", `The manifest has more than ${limits.manifestBytes} bytes.`)
  }
  const sealed = readManifest(source)
  checkManifestLimits(sealed.manifest, sealed.bytes.length, limits)
  return sealed
}
