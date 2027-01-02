import { ArtifactError } from "../errors.ts"
import { checkedContent } from "../format/files.ts"
import { readManifest, type PackedFile, type SealedManifest } from "../format/manifest.ts"
import type { Publication } from "../publication.ts"
import type { Person } from "../server/people.ts"
import type { Page } from "../server/store.ts"
import { artifactOf, pageOf, spaceOf, versionOf, type RemoteArtifact, type RemoteSpace, type RemoteVersion } from "./answers.ts"
import { commentsAt, type RemoteComments } from "./comments.ts"
import { dataAt, type RemoteData } from "./data.ts"
import { Connection, type ClientOptions } from "./connection.ts"
import { pathOf } from "./paths.ts"
import { Publisher, type RemoteSaved } from "./publish.ts"
import { isHash, Reader, wrongAnswer } from "./untrusted.ts"

export interface Cursor {
  /** `next` of the page before. */
  cursor?: string
}

/** Artifacts at another home, for one person or for their agents. Every answer is checked. */
export interface Client {
  /** Whom the token stands for. Show it, so that nobody connects the wrong account unnoticed. */
  me(): Promise<Person>
  listSpaces(page?: Cursor): Promise<Page<RemoteSpace>>
  /** The most recently changed first. */
  list(page?: Cursor & { space?: string }): Promise<Page<RemoteArtifact>>
  get(artifactId: string): Promise<RemoteArtifact>
  /**
   * Ask this before you show a copy that you keep. If nothing has changed, you get the same object back. If it fails
   * with `not_found` or `gone`, delete the copy.
   */
  refresh(artifact: RemoteArtifact): Promise<RemoteArtifact>
  /** The newest first. One that was deleted stays in the list. */
  listVersions(artifactId: string, page?: Cursor): Promise<Page<RemoteVersion>>
  /** Checks every rule, and that it's this version. */
  readVersion(artifactId: string, versionId: string): Promise<SealedManifest>
  /**
   * A file from a manifest. The stream fails if the size or the hash is wrong, which is only known at the end. So
   * save it first, and use it once the stream has ended.
   */
  openFile(artifactId: string, file: Pick<PackedFile, "sha256" | "size">, options?: { signal?: AbortSignal }): Promise<ReadableStream<Uint8Array>>
  /**
   * Sends the files that are missing, then the manifest. If the connection is lost, it tries again. If that fails too,
   * call it later with the same arguments, and it goes on where it stopped. For a new artifact, this needs a `key` of
   * your own that you have saved.
   */
  publish(publication: Publication, options?: { signal?: AbortSignal }): Promise<RemoteSaved>
  /** Only at a home with the feature `comments`. */
  comments: RemoteComments
  /** What pages have saved. Only at a home with the feature `data`. */
  data: RemoteData
  deleteVersion(artifactId: string, versionId: string): Promise<void>
  /** Deleting it again is a success. */
  deleteArtifact(artifactId: string): Promise<void>
}

const queryOf = (fields: Record<string, string | undefined>) => {
  const given = Object.entries(fields).filter((field): field is [string, string] => field[1] !== undefined)
  return given.length > 0 ? `?${new URLSearchParams(given)}` : ""
}

function checkedHash(hash: string, what: string): string {
  if (isHash(hash)) return hash
  throw new ArtifactError("not_found", `There is no such ${what}.`)
}

export function createClient(options: ClientOptions): Client {
  const connection = new Connection(options)
  const { home } = options
  const read = async (path: string, what: string) =>
    new Reader((await connection.json("GET", path)).value, connection.server, what)
  const list = async <Item>(path: string, what: string, item: (row: Reader) => Item) =>
    pageOf((await connection.json("GET", path)).value, connection.server, what, item)

  const load = async (id: string, tag?: string): Promise<RemoteArtifact | null> => {
    const headers = tag === undefined ? {} : { "if-none-match": tag }
    const { status, headers: said, value } = await connection.json("GET", pathOf("artifacts", id), { headers })
    if (status === 304 && tag !== undefined) return null
    const artifact = artifactOf(new Reader(value, connection.server, "artifact"))
    if (artifact.id !== id) throw wrongAnswer("It's about another artifact.")
    const newTag = said.get("etag")
    return newTag === null ? artifact : { ...artifact, tag: newTag }
  }
  const get = async (id: string) => {
    const artifact = await load(id)
    if (!artifact) throw wrongAnswer("It has no content.")
    return artifact
  }

  return {
    me: async () => (await read("me", "me")).person(),
    listSpaces: ({ cursor } = {}) => list(`spaces${queryOf({ cursor })}`, "spaces", spaceOf),
    list: ({ cursor, space } = {}) => list(`artifacts${queryOf({ space, cursor })}`, "artifacts", artifactOf),
    get,
    refresh: async (artifact) => (artifact.tag === undefined ? get(artifact.id) : await load(artifact.id, artifact.tag) ?? artifact),
    listVersions: async (id, { cursor } = {}) => list(`${pathOf("artifacts", id)}/versions${queryOf({ cursor })}`, "versions", versionOf),
    readVersion: async (id, version) => {
      const path = `${pathOf("artifacts", id)}/${pathOf("versions", checkedHash(version, "version"))}`
      const bytes = await connection.bytes(path, Math.min(home.limits.manifestBytes, 16 << 20))
      try {
        return readManifest(bytes, version)
      } catch (error) {
        throw wrongAnswer(error instanceof Error ? error.message : "It isn't a manifest.")
      }
    },
    openFile: async (id, { sha256, size }, { signal } = {}) => {
      const path = `${pathOf("artifacts", id)}/${pathOf("files", checkedHash(sha256, "file"))}`
      const content = await connection.stream(path, signal)
      return content.pipeThrough(checkedContent({ sha256, size }))
    },
    publish: async (publication, { signal } = {}) => new Publisher(connection, home, signal).publish(publication),
    comments: commentsAt(connection),
    data: dataAt(connection),
    deleteVersion: async (id, version) => {
      await connection.json("DELETE", `${pathOf("artifacts", id)}/${pathOf("versions", checkedHash(version, "version"))}`)
    },
    deleteArtifact: async (id) => {
      await connection.json("DELETE", pathOf("artifacts", id))
    },
  }
}
