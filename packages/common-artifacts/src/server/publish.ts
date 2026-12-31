import { ArtifactError } from "../errors.ts"
import { describeFile } from "../format/files.ts"
import { makeManifest, type ManifestFields, type PackedFile, type SealedManifest } from "../format/manifest.ts"
import { checkManifestLimits } from "./checks.ts"
import type { Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller } from "./people.ts"
import type { Publishing, Saved } from "./publishing.ts"
import type { Uploads } from "./uploads.ts"

export interface FileWithContent {
  path: string
  content: Blob | Uint8Array | string
  /** Follows from the name if you leave it out. */
  type?: string
}

export type Publication = Pick<ManifestFields, "title" | "text"> &
  Partial<ManifestFields> & {
    /** One without `content` has to be there already, such as one from the version before. */
    files: (FileWithContent | PackedFile)[]
  } & (
    | { space: string; key?: string }
    | { artifact: string; basedOn: string }
  )

interface Parts<Context> {
  host: ArtifactHost<Context>
  gate: Gate<Context>
  uploads: Uploads<Context>
  publishing: Publishing<Context>
}

/** Makes the manifest, saves the files that are missing, and publishes, all in one call. */
export async function publish<Context>(
  { host, gate, uploads, publishing }: Parts<Context>,
  caller: Caller<Context>,
  publication: Publication,
): Promise<Saved> {
  const { files, ...rest } = publication
  const contents = new Map<string, Blob>()
  const described = files.map(async (file): Promise<PackedFile> => {
    if (!("content" in file)) return file
    const content = file.content instanceof Blob ? file.content : new Blob([blobPart(file.content)])
    const packed = await describeFile(file.path, content, file.type)
    contents.set(packed.sha256, content)
    return packed
  })
  const { fields, target } = split(rest)
  const sealed = makeManifest({ ...fields, files: await Promise.all(described) })
  checkManifestLimits(sealed.manifest, sealed.bytes.length, host.limits)

  const scope = "space" in target
    ? (await gate.space(caller, target.space)).fileScope
    : (await gate.open(caller, target.artifact, "write")).artifact.fileScope
  const save = () => "space" in target
    ? publishing.create(caller, { ...target, manifest: sealed.bytes })
    : publishing.add(caller, { ...target, manifest: sealed.bytes })

  const send = () => sendMissing(uploads, caller, scope, sealed, contents)
  await send()
  try {
    return await save()
  } catch (error) {
    // Cleaning up can only come in between if sending took more than a day.
    if (!(error instanceof ArtifactError && error.code === "missing_files")) throw error
    await send()
    return save()
  }
}

const blobPart = (content: Uint8Array | string) => (typeof content === "string" ? content : new Uint8Array(content))

type Target = { space: string; key: string } | { artifact: string; basedOn: string }

function split(rest: Omit<Publication, "files">): { fields: Omit<ManifestFields, "kind" | "entry" | "network">; target: Target } {
  const { space, key, artifact, basedOn, ...fields } = rest as typeof rest & Partial<Record<string, string>>
  if (space !== undefined) return { fields, target: { space, key: key ?? crypto.randomUUID() } }
  if (artifact === undefined || basedOn === undefined) {
    throw new ArtifactError("invalid", "Name either the space for a new artifact, or the artifact and `basedOn`.")
  }
  return { fields, target: { artifact, basedOn } }
}

async function sendMissing<Context>(
  uploads: Uploads<Context>,
  caller: Caller<Context>,
  scope: string,
  { manifest }: SealedManifest,
  contents: Map<string, Blob>,
): Promise<void> {
  const hashes = [...new Set(manifest.files.map((file) => file.sha256))]
  for (const sha256 of await uploads.missingIn(scope, caller, hashes)) {
    const content = contents.get(sha256)
    // Without content, saving says that it's missing.
    if (content) await uploads.uploadTo(scope, caller, { sha256, size: content.size }, content.stream())
  }
}
