import { ArtifactError } from "./errors.ts"
import type { Manifest } from "./format/manifest.ts"

export interface Limits {
  /** The largest file, in bytes. */
  fileBytes: number
  /** All files of a version together, in bytes. */
  versionBytes: number
  /** Files in a version. */
  files: number
  /** The largest manifest, in bytes, such as 1048576. */
  manifestBytes: number
  /** The largest value that a page can save, as JSON. 65536 if you leave it out. */
  recordBytes?: number
  /** The most values that pages can save in one artifact. 10000 if you leave it out. */
  records?: number
}

export const recordLimits = ({ recordBytes = 1 << 16, records = 10_000 }: Limits) => ({ recordBytes, records })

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
