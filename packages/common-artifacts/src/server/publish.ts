import { ArtifactError } from "../errors.ts"
import type { SealedManifest } from "../format/manifest.ts"
import { checkManifestLimits } from "../limits.ts"
import { sealed, type Publication } from "../publication.ts"
import type { Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller } from "./people.ts"
import type { Publishing, Saved } from "./publishing.ts"
import type { Uploads } from "./uploads.ts"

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
  const { manifest: made, contents, target } = await sealed(publication)
  checkManifestLimits(made.manifest, made.bytes.length, host.limits)

  const scope = await gate.scopeOf(caller, target)
  const save = () => "space" in target
    ? publishing.create(caller, { ...target, manifest: made.bytes })
    : publishing.add(caller, { ...target, manifest: made.bytes })

  const send = () => sendMissing(uploads, caller, scope, made, contents)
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
