import { ArtifactError } from "../errors.ts"
import { Arrival } from "./arrival.ts"
import { checkedHashes } from "./checks.ts"
import type { FileRef } from "./files.ts"
import type { Gate } from "./gate.ts"
import type { ArtifactHost } from "./host.ts"
import type { Caller } from "./people.ts"
import { Trash } from "./trash.ts"

export interface FileToSend {
  sha256: string
  /** If it's known. */
  size?: number
}

function newKey(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16))
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("")
}

export class Uploads<Context> {
  readonly #host: ArtifactHost<Context>
  readonly #gate: Gate<Context>
  readonly #trash: Trash<Context>

  constructor(host: ArtifactHost<Context>, gate: Gate<Context>, trash: Trash<Context>) {
    this.#host = host
    this.#gate = gate
    this.#trash = trash
  }

  /** Which of these files the caller has to send first. The others stay for at least another day. */
  async missing(caller: Caller<Context>, spaceId: string, hashes: string[]): Promise<string[]> {
    const sha256 = checkedHashes(hashes, this.#host.limits)
    const { fileScope } = await this.#gate.space(caller, spaceId)
    return this.missingIn(fileScope, caller, sha256)
  }

  async upload(
    caller: Caller<Context>,
    spaceId: string,
    file: FileToSend,
    content: ReadableStream<Uint8Array>,
  ): Promise<void> {
    checkedHashes([file.sha256], this.#host.limits)
    const { fileScope } = await this.#gate.space(caller, spaceId)
    await this.uploadTo(fileScope, caller, file, content)
  }

  async missingIn(scope: string, caller: Caller<Context>, sha256: string[]): Promise<string[]> {
    if (sha256.length === 0) return []
    const kept = await this.#host.store.keepFiles({ caller, scope, sha256, at: this.#now() })
    const known = new Set(kept.map((file) => file.sha256))
    return sha256.filter((hash) => !known.has(hash))
  }

  async uploadTo(
    scope: string,
    caller: Caller<Context>,
    { sha256, size }: FileToSend,
    content: ReadableStream<Uint8Array>,
  ): Promise<void> {
    const { store, limits } = this.#host
    if (size !== undefined && size > limits.fileBytes) {
      throw new ArtifactError("too_large", `The file has ${size} bytes. At most ${limits.fileBytes} are allowed.`)
    }
    const file: FileRef = { scope, key: newKey() }
    await store.startUpload({ caller, file, sha256, at: this.#now() })
    const arrival = new Arrival(content, { sha256, most: limits.fileBytes, ...(size !== undefined && { size }) })
    try {
      await this.#put(file, arrival, size)
    } catch (error) {
      await this.#trash.empty([file])
      throw error
    }
    const result = await store.finishUpload(file, arrival.size)
    if (result === "kept") return
    await this.#trash.empty([file])
    if (result === "expired") throw new ArtifactError("internal", "Sending the file took too long. Send it again.")
  }

  async #put(file: FileRef, arrival: Arrival, size: number | undefined): Promise<void> {
    try {
      await this.#host.files.put(file, arrival.body, size)
    } catch (error) {
      // The storage may have put the reason into an error of its own.
      throw arrival.failure ?? error
    }
    if (arrival.failure !== undefined) throw arrival.failure
    if (!arrival.isComplete) throw new Error("The storage didn't read the whole file, but said that it was saved.")
  }

  #now(): Date {
    return this.#host.now?.() ?? new Date()
  }
}
