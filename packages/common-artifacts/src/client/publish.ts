import { ArtifactError } from "../errors.ts"
import { checkManifestLimits } from "../limits.ts"
import { sealed, type Destination, type Publication, type Target } from "../publication.ts"
import { artifactOf, pageOf, versionOf, type RemoteArtifact } from "./answers.ts"
import type { Connection } from "./connection.ts"
import type { Home } from "./discover.ts"
import { pathOf } from "./paths.ts"
import { Reader, wrongAnswer } from "./untrusted.ts"

export interface RemoteSaved {
  /** `repeated` and `unchanged` are successes that changed nothing. */
  result: "created" | "repeated" | "added" | "unchanged"
  /** As it is now. Someone else may have published after you. */
  artifact: RemoteArtifact
}

const AT_ONCE = 4
const ROUNDS = 3

const placeOf = (to: Destination) => ("space" in to ? pathOf("spaces", to.space) : pathOf("artifacts", to.artifact))

export class Publisher {
  readonly #connection: Connection
  readonly #home: Home
  readonly #signal: AbortSignal | undefined

  constructor(connection: Connection, home: Home, signal?: AbortSignal) {
    this.#connection = connection
    this.#home = home
    this.#signal = signal
  }

  async publish(publication: Publication): Promise<RemoteSaved> {
    if (!this.#home.features.includes("push")) throw new ArtifactError("not_allowed", "This home doesn't take artifacts from others.")
    const { manifest: made, contents, target } = await sealed(publication)
    checkManifestLimits(made.manifest, made.bytes.length, this.#home.limits)
    const hashes = [...new Set(made.manifest.files.map((file) => file.sha256))]
    const manifest = new TextDecoder("utf-8", { ignoreBOM: true }).decode(made.bytes)
    for (let round = 1; ; round++) {
      await this.#send(target, hashes, contents)
      try {
        return await this.#save(target, made.id, manifest)
      } catch (error) {
        // The home may have cleaned up files if the connection was lost for a long time.
        const isMissing = error instanceof ArtifactError && error.code === "missing_files"
        if (!isMissing || round >= ROUNDS) throw error
      }
    }
  }

  async #send(to: Destination, hashes: string[], contents: Map<string, Blob>): Promise<void> {
    if (hashes.length === 0) return
    const { value } = await this.#connection.json("POST", `${placeOf(to)}/missing`, { json: { sha256: hashes }, ...this.#signaled })
    const answer = new Reader(value, this.#connection.server, "missing")
    const asked = answer.texts("sha256")
    const missing = hashes.filter((hash) => asked.includes(hash))
    const unknown = missing.filter((hash) => !contents.has(hash))
    if (unknown.length > 0) {
      throw new ArtifactError("missing_files", `The home needs ${unknown.length} files that came without content.`, { sha256: unknown })
    }
    const uploads = answer.has("uploads") ? answer.inner("uploads") : null
    const waiting = [...missing]
    const work = async () => {
      for (let hash = waiting.shift(); hash !== undefined; hash = waiting.shift()) {
        const content = contents.get(hash)
        if (content) await this.#upload(to, hash, content, uploads?.has(hash) ? uploads.inner(hash) : null)
      }
    }
    await Promise.all(Array.from({ length: AT_ONCE }, work))
  }

  async #upload(to: Destination, hash: string, content: Blob, place: Reader | null): Promise<void> {
    if (!place) return this.#connection.put(`${placeOf(to)}/${pathOf("files", hash)}`, content, this.#signal)
    const headers = place.has("headers") ? Object.entries(place.value("headers") as object) : []
    const texts = headers.filter((header): header is [string, string] => typeof header[1] === "string")
    await this.#connection.putElsewhere(place.text("url"), Object.fromEntries(texts), content, this.#signal)
  }

  async #save(target: Target, id: string, manifest: string): Promise<RemoteSaved> {
    const isNew = "space" in target
    try {
      const { status, value } = await this.#connection.json("POST", isNew ? "artifacts" : `${placeOf(target)}/versions`, {
        json: isNew ? { space: target.space, manifest } : { basedOn: target.basedOn, manifest },
        ...(isNew && { headers: { "idempotency-key": target.key } }),
        ...this.#signaled,
      })
      const artifact = artifactOf(new Reader(value, this.#connection.server, "artifact"))
      const isOther = !isNew && artifact.id !== target.artifact
      if (isOther || (status === 201 && artifact.current !== id)) throw wrongAnswer("It's about something else.")
      if (isNew) return { result: status === 201 ? "created" : "repeated", artifact }
      return { result: status === 201 ? "added" : "unchanged", artifact }
    } catch (error) {
      if (isNew || !(error instanceof ArtifactError && error.code === "conflict")) throw error
      const artifact = await this.#savedBefore(target, id)
      if (artifact) return { result: "added", artifact }
      throw error
    }
  }

  /** The answer to an earlier attempt can have been lost, and someone else published since. */
  async #savedBefore({ artifact: artifactId, basedOn }: { artifact: string; basedOn: string }, id: string) {
    const place = pathOf("artifacts", artifactId)
    const { server } = this.#connection
    const artifact = artifactOf(new Reader((await this.#connection.json("GET", place, this.#signaled)).value, server, "artifact"))
    const history = await this.#connection.json("GET", `${place}/versions`, this.#signaled)
    const { items } = pageOf(history.value, server, "versions", versionOf)
    const isMine = items.some((version) =>
      version.id === id && version.basedOn === basedOn && !version.deleted
      && artifact.me !== undefined && version.by?.person?.id === artifact.me)
    return isMine ? artifact : null
  }

  get #signaled(): { signal?: AbortSignal } {
    return this.#signal ? { signal: this.#signal } : {}
  }
}
