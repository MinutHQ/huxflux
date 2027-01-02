import { mediaTypeOf } from "@common-artifacts/sdk/format"
import { ArtifactError, type Artifacts, type Caller, type FileWithContent, type Publication } from "@common-artifacts/sdk/server"

import { EditingError } from "./messages.ts"
import type { Text } from "./room.ts"

const LARGEST = 2 << 20
const KINDS = new Map<string | undefined, Text["kind"]>([["text/markdown", "markdown"], ["text/html", "html"]])

export const kindOfFile = (type: string | undefined) => KINDS.get(type?.split(";")[0]?.trim().toLowerCase())

/** Whoever may change an artifact, asked each time, because that can end at any moment. */
export async function checkWrite<Context>(artifacts: Artifacts<Context>, caller: Caller<Context>, artifactId: string) {
  const artifact = await artifacts.get(caller, artifactId)
  const { can, agents } = artifact.access
  if (can.includes("write") && (caller.actingAs === "person" || agents.includes("write"))) return artifact
  throw new ArtifactError("not_allowed", "You can see this artifact, but not change it.")
}

/** The main file of a version, if it can be edited. */
export async function readText<Context>(
  artifacts: Artifacts<Context>, caller: Caller<Context>, artifactId: string, version: string,
): Promise<Text> {
  const { manifest } = await artifacts.readVersion(caller, artifactId, version)
  const file = manifest.files.find(({ path }) => path === manifest.entry)
  const kind = kindOfFile(file?.type)
  if (!file || !kind) throw new EditingError("not_editable", "Only documents and pages can be edited so far.")
  if (file.size > LARGEST) throw new EditingError("too_large_to_edit", "Only files of up to 2 MB can be edited together.")
  const content = await (await artifacts.openFile(caller, artifactId, file.sha256)).read()
  return { version, manifest, kind, source: await new Response(content).text() }
}

/** The same version with another text in its main file. */
export function withSource(artifact: string, { manifest, version }: Text, source: string): Publication {
  // Whoever made the version before didn't make this one.
  const { format: _format, files, madeBy: _madeBy, ...fields } = manifest
  const changed = files.map((file) => (file.path === manifest.entry ? { path: file.path, type: file.type, content: source } : file))
  return { ...(fields as Omit<Publication, "files" | "space">), artifact, basedOn: version, files: changed } as Publication
}

/** The main file that somebody publishes, as text. */
export async function sourceOf({ files, entry }: Pick<Publication, "files" | "entry">): Promise<{ file: FileWithContent; source: string } | null> {
  const isText = ({ path, type }: { path: string; type?: string }) => kindOfFile(type ?? mediaTypeOf(path)) !== undefined
  const file = files.find((one) => (entry === undefined ? isText(one) : one.path === entry))
  if (!file || !("content" in file) || !isText(file)) return null
  const content = typeof file.content === "string" ? file.content : new Blob([file.content as BlobPart])
  return { file, source: typeof content === "string" ? content : await content.text() }
}
