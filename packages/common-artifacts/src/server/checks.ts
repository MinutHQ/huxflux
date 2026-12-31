import { ArtifactError } from "../errors.ts"
import { readManifest, type Manifest, type SealedManifest } from "../format/manifest.ts"
import type { Limits } from "./host.ts"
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

export function checkedKey(key: string): string {
  if (/^[\x20-\x7e]{1,255}$/.test(key)) return key
  throw new ArtifactError("invalid", "The idempotency key must have 1 to 255 characters, all of them ASCII.")
}

/** Works without any of the files, so ask before they are sent. */
export function checkManifestLimits(manifest: Manifest, bytes: number, limits: Limits): void {
  const refuse = (text: string) => { throw new ArtifactError("too_large", text) }
  if (bytes > limits.manifestBytes) refuse(`The manifest has ${bytes} bytes. At most ${limits.manifestBytes} are allowed.`)
  const { files } = manifest
  if (files.length > limits.files) refuse(`The artifact has ${files.length} files. At most ${limits.files} are allowed.`)
  const large = files.find((file) => file.size > limits.fileBytes)
  if (large) refuse(`${large.path} has ${large.size} bytes. At most ${limits.fileBytes} are allowed.`)
  const total = files.reduce((sum, file) => sum + file.size, 0)
  if (total > limits.versionBytes) refuse(`The files have ${total} bytes. At most ${limits.versionBytes} are allowed.`)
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
