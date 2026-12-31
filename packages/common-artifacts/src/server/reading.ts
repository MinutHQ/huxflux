import { ArtifactError } from "../errors.ts"
import { readManifest, type SealedManifest } from "../format/manifest.ts"
import { checkedHashes, checkedPage, isHash, isId, notFound } from "./checks.ts"
import type { ByteRange, StoredFile } from "./files.ts"
import type { Artifact, Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller, Viewer } from "./people.ts"
import { rightsOf } from "./rights.ts"
import type { Page, PageRequest, Space, VersionRow } from "./store.ts"

export interface OpenFile {
  sha256: string
  /** Of the whole file. */
  size: number
  /** Call it once. It fails if the file isn't in your storage. */
  read(range?: ByteRange): Promise<ReadableStream<Uint8Array>>
}

export class Reading<Context> {
  readonly #host: ArtifactHost<Context>
  readonly #gate: Gate<Context>

  constructor(host: ArtifactHost<Context>, gate: Gate<Context>) {
    this.#host = host
    this.#gate = gate
  }

  listSpaces(caller: Caller<Context>, page: Partial<PageRequest> = {}): Promise<Page<Space>> {
    return this.#host.store.listSpaces(caller, checkedPage(page))
  }

  async list(caller: Caller<Context>, page: Partial<PageRequest> & { space?: string } = {}): Promise<Page<Artifact>> {
    const { space } = page
    if (space !== undefined && !(isId(space) && await this.#host.store.getSpace(caller, space))) throw notFound("space")
    const request = { ...checkedPage(page), ...(space !== undefined && { space }) }
    const { items, next } = await this.#host.store.listArtifacts(caller, request)
    const readable = items.filter(({ access }) => rightsOf(caller, access).length > 0)
    return { items: readable.map((item) => this.#gate.shown(item)), ...(next !== undefined && { next }) }
  }

  async get(viewer: Viewer<Context>, artifactId: string): Promise<Artifact> {
    return this.#gate.shown(await this.#gate.open(viewer, artifactId))
  }

  async listVersions(
    viewer: Viewer<Context>,
    artifactId: string,
    page: Partial<PageRequest> = {},
  ): Promise<Page<VersionRow>> {
    await this.#gate.open(viewer, artifactId)
    return this.#host.store.listVersions(artifactId, checkedPage(page))
  }

  async readVersion(viewer: Viewer<Context>, artifactId: string, versionId: string): Promise<SealedManifest> {
    await this.#gate.open(viewer, artifactId)
    const bytes = isHash(versionId) ? await this.#host.store.getManifest(artifactId, versionId) : null
    if (bytes === "deleted") throw new ArtifactError("gone", "This version was deleted.")
    if (!bytes) throw notFound("version")
    try {
      return readManifest(bytes, versionId)
    } catch (error) {
      throw new Error(`The database has another manifest for version ${versionId} than it got.`, { cause: error })
    }
  }

  async openFile(viewer: Viewer<Context>, artifactId: string, sha256: string): Promise<OpenFile> {
    await this.#gate.open(viewer, artifactId)
    checkedHashes([sha256], this.#host.limits)
    const file = await this.#host.store.getFile(artifactId, sha256)
    if (!file) throw notFound("file")
    return { sha256, size: file.size, read: (range) => this.#content(file, range) }
  }

  async #content({ scope, key }: StoredFile, range?: ByteRange): Promise<ReadableStream<Uint8Array>> {
    const content = await this.#host.files.get({ scope, key }, range)
    if (!content) throw new Error(`The file ${key} is in the database, but not in the storage.`)
    return content
  }
}
