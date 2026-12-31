import { ArtifactError } from "../errors.ts"
import type { SealedManifest } from "../format/manifest.ts"
import { sha256 } from "../format/sha256.ts"
import { checkedKey, checkedManifest, isHash, notFound, plainText } from "./checks.ts"
import type { StoredFile } from "./files.ts"
import type { Artifact, Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller } from "./people.ts"
import { authorOf, rightsOf } from "./rights.ts"
import type { AddResult, ArtifactRow, CreateResult, NewVersion } from "./store.ts"
import type { Trash } from "./trash.ts"

export interface NewArtifact {
  space: string
  /** The exact bytes, or the same as text. */
  manifest: Uint8Array | string
  /** The same key never creates a second artifact. Use the same one if you have to try again. */
  key: string
}

export interface NextVersion {
  artifact: string
  /** The version that it was made from. It has to be the current one. */
  basedOn: string | null
  manifest: Uint8Array | string
}

export interface Saved {
  /** `repeated` and `unchanged` are successes that changed nothing. */
  result: "created" | "repeated" | "added" | "unchanged"
  artifact: Artifact
}

const missingFiles = (hashes: string[]) =>
  new ArtifactError("missing_files", `${hashes.length} of the files have to be sent first.`, { sha256: hashes })

const refusals = {
  not_found: () => notFound("artifact"),
  not_allowed: () => new ArtifactError("not_allowed", "You aren't allowed to do this."),
}

export class Publishing<Context> {
  readonly #host: ArtifactHost<Context>
  readonly #gate: Gate<Context>
  readonly #trash: Trash<Context>

  constructor(host: ArtifactHost<Context>, gate: Gate<Context>, trash: Trash<Context>) {
    this.#host = host
    this.#gate = gate
    this.#trash = trash
  }

  async create(caller: Caller<Context>, { space: spaceId, manifest, key }: NewArtifact): Promise<Saved> {
    checkedKey(key)
    const sealed = checkedManifest(manifest, this.#host.limits)
    const space = await this.#gate.space(caller, spaceId)
    if (!space.canPush) throw new ArtifactError("not_allowed", "You can't create artifacts in this space.")
    const version = await this.#version(caller, space.fileScope, sealed)
    const request = sha256(new TextEncoder().encode(JSON.stringify([space.id, sealed.id])))
    const result = await this.#host.store.createArtifact(caller, { space, version, idempotency: { key, request } })
    return this.#created(caller, result)
  }

  #created(caller: Caller<Context>, created: CreateResult): Saved {
    switch (created.result) {
      case "gone":
        throw new ArtifactError("gone", "The artifact of this idempotency key was deleted.")
      case "key_reused":
        throw new ArtifactError("invalid", "This idempotency key was used for another manifest or space.")
      case "missing_files":
        throw missingFiles(created.sha256)
      case "repeated":
        if (rightsOf(caller, created.access).length === 0) throw notFound("artifact")
        return { result: "repeated", artifact: this.#gate.shown(created) }
      case "created":
        return { result: "created", artifact: this.#gate.shown(created) }
      default:
        throw refusals[created.result]()
    }
  }

  async add(caller: Caller<Context>, { artifact: artifactId, basedOn, manifest }: NextVersion): Promise<Saved> {
    const { artifact, access } = await this.#gate.open(caller, artifactId, "write")
    if (basedOn !== null && !isHash(basedOn)) {
      throw new ArtifactError("invalid", "basedOn: must be the ID of a version, which has 64 lowercase hexadecimal digits")
    }
    const version = await this.#version(caller, artifact.fileScope, checkedManifest(manifest, this.#host.limits))
    // No version has an empty ID, so without a base it's a conflict.
    const added = await this.#host.store.addVersion(caller, { artifactId, basedOn: basedOn ?? "", version })
    const shown = (row: ArtifactRow) => this.#gate.shown({ artifact: row, access })
    return this.#added(caller, artifactId, added, shown)
  }

  async #added(
    caller: Caller<Context>,
    artifactId: string,
    added: AddResult,
    shown: (row: ArtifactRow) => Artifact,
  ): Promise<Saved> {
    switch (added.result) {
      case "gone":
        // If the whole artifact was deleted meanwhile, not everyone may hear that.
        await this.#gate.open(caller, artifactId)
        throw new ArtifactError("gone", "This version was deleted, so it can't be published again.")
      case "conflict": {
        const { current, updatedBy } = added.artifact
        const text = "Someone else has published a version since the one that yours is based on. Read it and try again."
        throw new ArtifactError("conflict", text, { current, updatedBy })
      }
      case "missing_files":
        throw missingFiles(added.sha256)
      case "added":
      case "unchanged":
        return { result: added.result, artifact: shown(added.artifact) }
      default:
        throw refusals[added.result]()
    }
  }

  /** Asks for the files in the same way as `missing`, so that nobody finds out which files others have. */
  async #version(caller: Caller<Context>, scope: string, { id, bytes, manifest }: SealedManifest): Promise<NewVersion> {
    const at = this.#now()
    const hashes = [...new Set(manifest.files.map((file) => file.sha256))]
    const kept = hashes.length > 0 ? await this.#host.store.keepFiles({ caller, scope, sha256: hashes, at }) : []
    const files = new Map<string, StoredFile>(kept.map((file) => [file.sha256, file]))
    for (const { path, sha256: hash, size } of manifest.files) {
      const known = files.get(hash)
      if (known && known.size !== size) {
        throw new ArtifactError("invalid", `${path} has ${known.size} bytes instead of ${size}, as the manifest says.`)
      }
    }
    return {
      id,
      manifest: bytes,
      title: plainText(manifest.title),
      kind: plainText(manifest.kind),
      files: hashes.map((hash) => files.get(hash)).filter((file) => file !== undefined),
      missing: hashes.filter((hash) => !files.has(hash)),
      by: authorOf(caller),
      createdAt: at,
    }
  }

  /** Erases a version that should never have been published. The current one can't be deleted. */
  async deleteVersion(caller: Caller<Context>, artifactId: string, versionId: string): Promise<void> {
    const { artifact, access } = await this.#gate.open(caller, artifactId, "write")
    if (!access.mayDelete.versions) throw refusals.not_allowed()
    if (!isHash(versionId)) throw notFound("version")
    const input = { artifactId, versionId, by: authorOf(caller), at: this.#now() }
    const deleted = await this.#host.store.deleteVersion(caller, input)
    if (deleted.result === "deleted") await this.#trash.empty(deleted.unused)
    else if (deleted.result === "not_found") throw notFound("version")
    else if (deleted.result === "not_allowed") throw refusals.not_allowed()
    else {
      const text = "This is the current version. Publish another one first, then delete this one."
      throw new ArtifactError("conflict", text, { current: versionId, updatedBy: artifact.updatedBy })
    }
  }

  /** Deleting it again is a success. */
  async deleteArtifact(caller: Caller<Context>, artifactId: string): Promise<void> {
    const found = await this.#gate.openToDelete(caller, artifactId)
    if (!found) return
    if (!found.access.mayDelete.artifact) throw refusals.not_allowed()
    const input = { artifactId, by: authorOf(caller), at: this.#now() }
    const deleted = await this.#host.store.deleteArtifact(caller, input)
    if (deleted.result !== "deleted") throw refusals[deleted.result]()
    await this.#trash.empty(deleted.unused)
  }

  #now(): Date {
    return this.#host.now?.() ?? new Date()
  }
}
