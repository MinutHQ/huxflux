import { ArtifactError } from "../errors.ts"
import { mediaTypeOf } from "./media-types.ts"
import type { PackedFile } from "./manifest.ts"
import { Sha256 } from "./sha256.ts"

export type Content = ReadableStream<Uint8Array> | Blob | Uint8Array | string

export interface FileProof {
  sha256: string
  size: number
}

export interface Expected {
  sha256?: string
  /** The exact size. */
  size?: number
  /** The largest size that is allowed. */
  most?: number
}

function chunksOf(content: Content): ReadableStream<Uint8Array> {
  if (content instanceof ReadableStream) return content
  const blob = content instanceof Blob ? content : new Blob([typeof content === "string" ? content : new Uint8Array(content)])
  return blob.stream()
}

/** Hashes a file without keeping it in memory. */
export async function hashContent(content: Content): Promise<FileProof> {
  const hash = new Sha256()
  const reader = chunksOf(content).getReader()
  for (let next = await reader.read(); !next.done; next = await reader.read()) hash.update(next.value)
  const { size } = hash
  return { sha256: hash.digest(), size }
}

/** What a manifest says about a file. The type comes from its name if you don't give one. */
export async function describeFile(path: string, content: Content, type = mediaTypeOf(path)): Promise<PackedFile> {
  const { sha256, size } = await hashContent(content)
  return { path, type, size, sha256 }
}

/**
 * Passes a file on and checks it. It fails as soon as there are too many bytes, and at the end if the size or hash is
 * wrong. So whoever saves it must only count it as saved once the stream has ended without an error.
 */
export function checkedContent(expected: Expected): TransformStream<Uint8Array, Uint8Array> {
  const hash = new Sha256()
  const most = Math.min(expected.size ?? Infinity, expected.most ?? Infinity)
  return new TransformStream({
    transform(chunk, controller) {
      if (hash.size + chunk.length > most) {
        const isLimit = most === expected.most
        throw new ArtifactError(isLimit ? "too_large" : "invalid", `The file has more than ${most} bytes.`)
      }
      hash.update(chunk)
      controller.enqueue(chunk)
    },
    flush() {
      const { size } = hash
      if (expected.size !== undefined && size !== expected.size) {
        throw new ArtifactError("invalid", `The file has ${size} bytes instead of ${expected.size}.`)
      }
      const actual = hash.digest()
      if (expected.sha256 !== undefined && actual !== expected.sha256) {
        throw new ArtifactError("invalid", `The file's SHA-256 is ${actual} instead of ${expected.sha256}.`)
      }
    },
  })
}
