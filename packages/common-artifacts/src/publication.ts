import { ArtifactError } from "./errors.ts"
import { describeFile } from "./format/files.ts"
import { makeManifest, type ManifestFields, type PackedFile, type SealedManifest } from "./format/manifest.ts"

/** Where files are sent to: a space for a new artifact, or an artifact for its next version. */
export type Destination = { space: string } | { artifact: string }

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

const blobPart = (content: Uint8Array | string) => (typeof content === "string" ? content : new Uint8Array(content))

export type Target = { space: string; key: string } | { artifact: string; basedOn: string }

function split(rest: Omit<Publication, "files">): { fields: Omit<ManifestFields, "kind" | "entry" | "network">; target: Target } {
  const { space, key, artifact, basedOn, ...fields } = rest as typeof rest & Partial<Record<string, string>>
  if (space !== undefined) return { fields, target: { space, key: key ?? crypto.randomUUID() } }
  if (artifact === undefined || basedOn === undefined) {
    throw new ArtifactError("invalid", "Name either the space for a new artifact, or the artifact and `basedOn`.")
  }
  return { fields, target: { artifact, basedOn } }
}

/** Makes the manifest. `contents` has the files that came with content, by hash. */
export async function sealed(publication: Publication): Promise<{
  manifest: SealedManifest
  contents: Map<string, Blob>
  target: Target
}> {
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
  return { manifest: makeManifest({ ...fields, files: await Promise.all(described) }), contents, target }
}
