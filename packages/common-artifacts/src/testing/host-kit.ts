import { sha256 } from "../format/sha256.ts"
import type { CommentStore } from "../server/comment-store.ts"
import type { FileRef, FileStore, StoredFile } from "../server/files.ts"
import type { Action, Caller } from "../server/people.ts"
import type { RecordStore } from "../server/record-store.ts"
import { authorOf } from "../server/rights.ts"
import type { ArtifactRow, ArtifactStore, NewVersion, Space } from "../server/store.ts"

/** Yours, with an empty database. */
export interface HostUnderTest<Context = unknown> {
  store: ArtifactStore<Context>
  files: FileStore
  /** For the option `comments`. */
  comments?: CommentStore<Context>
  /** For the option `data`. */
  data?: RecordStore<Context>
  /** The ID of a space where both people may create artifacts. */
  space: string
  /**
   * Two people, without a `system`, so that their agents are your own. Whoever creates an artifact has to be able to
   * change and delete it. The other one must not see it until it's shared.
   */
  people: [Caller<Context>, Caller<Context>]
  /** What your own dialog for sharing does. */
  share(artifactId: string, person: Caller<Context>, can: Action[]): Promise<void>
}

export const DAY = 86_400_000
export const START = new Date("2027-01-04T09:30:00Z")
export const after = (days: number) => new Date(START.getTime() + days * DAY)

const encoder = new TextEncoder()

/** Sorts fields, so that their order doesn't count. */
const written = (value: unknown): string =>
  JSON.stringify(value, (_, field: unknown) =>
    typeof field === "object" && field !== null && !Array.isArray(field)
      ? Object.fromEntries(Object.entries(field).sort(([one], [other]) => (one < other ? -1 : 1)))
      : field,
  ) ?? "undefined"

export function same(actual: unknown, expected: unknown, what: string): void {
  if (written(actual) !== written(expected)) {
    throw new Error(`${what}: expected ${written(expected)}, got ${written(actual)}`)
  }
}

export const count = <T extends string>(results: { result: T }[]): Partial<Record<T, number>> => {
  const counts: Partial<Record<T, number>> = {}
  for (const { result } of results) counts[result] = (counts[result] ?? 0) + 1
  return counts
}

export const times = <T>(number: number, act: (index: number) => Promise<T>): Promise<T[]> =>
  Promise.all(Array.from({ length: number }, (_, index) => act(index)))

/** Short words for what the tests do with a host. */
export class Kit<Context> {
  readonly host: HostUnderTest<Context>
  readonly store: ArtifactStore<Context>
  readonly ada: Caller<Context>
  readonly kim: Caller<Context>
  readonly space: Space
  #keys = 0

  private constructor(host: HostUnderTest<Context>, space: Space) {
    this.host = host
    this.store = host.store
    ;[this.ada, this.kim] = host.people
    this.space = space
  }

  static async of<Context>(host: HostUnderTest<Context>): Promise<Kit<Context>> {
    for (const person of host.people) {
      const space = await host.store.getSpace(person, host.space)
      if (!space?.canPush) throw new Error(`${person.person.name} must be able to create artifacts in ${host.space}`)
      if (person === host.people[1]) return new Kit(host, space)
    }
    throw new Error("There must be two people")
  }

  agentOf({ person, context }: Caller<Context>): Caller<Context> {
    const base = { person, actingAs: "agent" as const, agent: { name: "Report agent" } }
    return context === undefined ? base : { ...base, context }
  }

  key(): string {
    return `${crypto.randomUUID()}-${++this.#keys}`
  }

  id(name: string): string {
    return sha256(encoder.encode(name))
  }

  version(name: string, files: StoredFile[] = [], caller: Caller<Context> = this.ada): NewVersion {
    const by = authorOf(caller)
    const manifest = encoder.encode(name)
    return { id: this.id(name), manifest, title: name, kind: "html", files, missing: [], by, createdAt: START }
  }

  async start(content: string, caller: Caller<Context> = this.ada, at = START): Promise<FileRef> {
    const file = { scope: this.space.fileScope, key: crypto.randomUUID().replaceAll("-", "") }
    await this.store.startUpload({ file, sha256: this.id(content), caller, at })
    return file
  }

  async upload(content: string, caller: Caller<Context> = this.ada, at = START): Promise<StoredFile> {
    await this.store.finishUpload(await this.start(content, caller, at), 5)
    const [found] = await this.keep([content], caller, at)
    if (!found) throw new Error(`keepFiles doesn't return ${content} right after it was sent`)
    return found
  }

  keep(contents: string[], caller: Caller<Context> = this.ada, at = START): Promise<StoredFile[]> {
    const sha256 = contents.map((content) => this.id(content))
    return this.store.keepFiles({ caller, scope: this.space.fileScope, sha256, at })
  }

  async isThere(content: string, caller: Caller<Context> = this.ada, at = START): Promise<boolean> {
    return (await this.keep([content], caller, at)).length > 0
  }

  tryCreate(name: string, files: StoredFile[] = [], caller: Caller<Context> = this.ada, key = this.key()) {
    const idempotency = { key, request: this.id(name) }
    return this.store.createArtifact(caller, { space: this.space, version: this.version(name, files, caller), idempotency })
  }

  async create(name: string, files: StoredFile[] = [], caller: Caller<Context> = this.ada): Promise<ArtifactRow> {
    const created = await this.tryCreate(name, files, caller)
    if (created.result !== "created") throw new Error(`createArtifact: expected created, got ${created.result}`)
    return created.artifact
  }

  add(artifactId: string, basedOn: string, name: string, files: StoredFile[] = [], caller: Caller<Context> = this.ada) {
    const version = this.version(name, files, caller)
    return this.store.addVersion(caller, { artifactId, basedOn: this.id(basedOn), version })
  }

  deleteVersion(artifactId: string, name: string, caller: Caller<Context> = this.ada, at = START) {
    return this.store.deleteVersion(caller, { artifactId, versionId: this.id(name), by: authorOf(caller), at })
  }

  deleteArtifact(artifactId: string, caller: Caller<Context> = this.ada, at = START) {
    return this.store.deleteArtifact(caller, { artifactId, by: authorOf(caller), at })
  }

  async history(artifactId: string) {
    return (await this.store.listVersions(artifactId, { limit: 100 })).items
  }
}
