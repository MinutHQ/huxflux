import type { FileRef, StoredFile } from "../server/files.ts"
import type { ArtifactRow } from "../server/store.ts"
import { after, count, same, START, times, type Kit } from "./host-kit.ts"

type Race = <Context>(kit: Kit<Context>) => Promise<void>

const MANY = 20
const ROUNDS = 10

/** No file of a version may ever be marked, and none can be missing after everything marked is forgotten. */
async function checkUsed<Context>(kit: Kit<Context>, used: [ArtifactRow, StoredFile][], marked: Set<string>) {
  await kit.store.forgetFiles([...marked].map((key) => ({ scope: kit.space.fileScope, key })))
  for (const [{ id }, file] of used) {
    same(marked.has(file.key), false, "a file of a version was marked as unused")
    same((await kit.store.getFile(id, file.sha256))?.key, file.key, "a file of a version")
  }
}

export const races: Record<string, Race> = {
  "20 editors on one version: only one wins": async (kit) => {
    for (let round = 0; round < ROUNDS; round++) {
      const { id } = await kit.create(`${round}`)
      const results = await times(MANY, (index) => kit.add(id, `${round}`, `${round}-${index}`))
      same(count(results), { added: 1, conflict: MANY - 1 }, "what they hear")
      same((await kit.history(id)).length, 2, "entries in the history")
    }
  },

  "20 requests with one key: one artifact": async (kit) => {
    for (let round = 0; round < ROUNDS; round++) {
      const key = kit.key()
      const results = await times(MANY, () => kit.tryCreate("v1", [], kit.ada, key))
      same(count(results), { created: 1, repeated: MANY - 1 }, "what they hear")
      const ids = new Set(results.map((created) => "artifact" in created && created.artifact.id))
      same(ids.size, 1, "artifacts")
      same((await kit.store.listArtifacts(kit.ada, { limit: 100 })).items.length, round + 1, "artifacts in the list")
    }
  },

  "20 uploads of one content finish at once: one is kept": async (kit) => {
    for (let round = 0; round < ROUNDS; round++) {
      const sent = await times(MANY, () => kit.start(`${round}`))
      const results = await Promise.all(sent.map(async (file) => ({ result: await kit.store.finishUpload(file, 5) })))
      same(count(results), { kept: 1, duplicate: MANY - 1 }, "what they hear")
      same((await kit.keep([`${round}`])).length, 1, "files with this content")
    }
  },

  "pushes against cleaning up: no version loses a file": async (kit) => {
    for (let round = 0; round < ROUNDS; round++) {
      const files = await times(MANY, (index) => kit.upload(`${round}-${index}`))
      const marked = new Set<string>()
      const clean = async () => {
        const unused = await kit.store.markUnusedFiles({ before: after(1), limit: 1000 })
        for (const { key } of unused) marked.add(key)
      }
      const [results] = await Promise.all([
        times(MANY, async (index) => {
          const file = files[index]
          if (!file) throw new Error("There is no such file")
          return { file, created: await kit.tryCreate(file.sha256, [file]) }
        }),
        times(3, clean),
      ])
      const used = results.flatMap(({ file, created }): [ArtifactRow, StoredFile][] => {
        if (created.result === "created") return [[created.artifact, file]]
        same(created.result, "missing_files", "a push whose file was cleaned up")
        return []
      })
      await clean()
      same(marked.size + used.length, MANY, "files that were either used or marked")
      await checkUsed(kit, used, marked)
    }
  },

  "deleting against pushes of the same file: no version loses it": async (kit) => {
    const results = await times(MANY, async (index) => {
      const name = `file-${index}`
      const file = await kit.upload(name)
      const { id } = await kit.create(`old-${index}`, [file])
      await kit.add(id, `old-${index}`, `clean-${index}`)
      const [deleted, created] = await Promise.all([
        kit.deleteVersion(id, `old-${index}`),
        kit.tryCreate(`new-${index}`, [file]),
      ])
      if (deleted.result !== "deleted") throw new Error(`deleteVersion: expected deleted, got ${deleted.result}`)
      return { file, created, unused: deleted.unused }
    })
    const marked = new Set(results.flatMap(({ unused }) => unused.map((file) => file.key)))
    const used = results.flatMap(({ file, created }): [ArtifactRow, StoredFile][] =>
      created.result === "created" ? [[created.artifact, file]] : [])
    same(marked.size + used.length, MANY, "files that were either used or free")
    await checkUsed(kit, used, marked)
  },

  "20 workers do everything at once: no error, and nothing is lost": (kit) => new Mix(kit).run(),
}

const CALLS = 30
/** Enough that many are in one version only, or in none. */
const CONTENTS = 40
/** Few, so that the workers meet. */
const ARTIFACTS = 30

/** Repeats itself, so that a failure can be looked at again. */
function random(seed: number): (below: number) => number {
  let state = seed + 1
  return (below) => {
    state = (Math.imul(state, 1_103_515_245) + 12_345) >>> 0
    return (state >>> 8) % below
  }
}

class Mix<Context> {
  readonly #kit: Kit<Context>
  #artifacts: string[] = []
  /** Files that the store has given up. */
  readonly #marked = new Set<string>()
  /** Which contents each version has, by its name. */
  readonly #versions = new Map<string, string[]>()

  constructor(kit: Kit<Context>) {
    this.#kit = kit
  }

  async run(): Promise<void> {
    await times(MANY, async (worker) => {
      const pick = random(worker)
      for (let call = 0; call < CALLS; call++) await this.#act(pick, `${worker}-${call}`)
    })
    while ((await this.#clean()) > 0);
    for (const id of this.#artifacts) await this.#check(id)
  }

  async #act(pick: (below: number) => number, name: string): Promise<void> {
    const artifact = this.#artifacts[pick(Math.max(1, this.#artifacts.length))]
    const action = pick(10)
    if (artifact === undefined || (action < 2 && this.#artifacts.length < ARTIFACTS)) return this.#create(name, await this.#files(pick, name))
    if (action < 6) return this.#add(artifact, name, await this.#files(pick, name))
    if (action < 8) return this.#deleteOld(artifact, pick)
    if (action === 8) {
      await this.#clean()
      return
    }
    this.#artifacts = this.#artifacts.filter((id) => id !== artifact)
    const deleted = await this.#kit.deleteArtifact(artifact)
    if (deleted.result === "deleted") await this.#forget(deleted.unused)
  }

  async #forget(files: FileRef[]): Promise<void> {
    for (const { key } of files) this.#marked.add(key)
    await this.#kit.store.forgetFiles(files)
  }

  /** Those that are there, and the others are sent. */
  async #files(pick: (below: number) => number, version: string): Promise<StoredFile[]> {
    const contents = [...new Set([`c${pick(CONTENTS)}`, `c${pick(CONTENTS)}`])]
    this.#versions.set(this.#kit.id(version), contents)
    const known = await this.#kit.keep(contents)
    for (const content of contents) {
      if (known.some((file) => file.sha256 === this.#kit.id(content))) continue
      await this.#kit.store.finishUpload(await this.#kit.start(content), 5)
    }
    return this.#kit.keep(contents)
  }

  #isComplete(name: string, files: StoredFile[]): boolean {
    return files.length === this.#versions.get(this.#kit.id(name))?.length
  }

  async #create(name: string, files: StoredFile[]): Promise<void> {
    if (!this.#isComplete(name, files)) return
    const created = await this.#kit.tryCreate(name, files)
    if (created.result === "created") this.#artifacts.push(created.artifact.id)
  }

  async #add(artifactId: string, name: string, files: StoredFile[]): Promise<void> {
    const found = await this.#kit.store.getArtifact(this.#kit.ada, artifactId)
    if (found?.result !== "found" || !this.#isComplete(name, files)) return
    const version = this.#kit.version(name, files)
    await this.#kit.store.addVersion(this.#kit.ada, { artifactId, basedOn: found.artifact.current, version })
  }

  async #deleteOld(artifactId: string, pick: (below: number) => number): Promise<void> {
    const history = await this.#kit.history(artifactId)
    const old = history[pick(Math.max(1, history.length))]
    if (!old) return
    const input = { artifactId, versionId: old.id, by: old.by, at: START }
    const deleted = await this.#kit.store.deleteVersion(this.#kit.ada, input)
    if (deleted.result === "deleted") await this.#forget(deleted.unused)
  }

  /** As if a day had passed, so that it hits everything that nobody uses yet. */
  async #clean(): Promise<number> {
    const unused = await this.#kit.store.markUnusedFiles({ before: after(1), limit: 5 })
    await this.#forget(unused)
    return unused.length
  }

  async #check(artifactId: string): Promise<void> {
    const found = await this.#kit.store.getArtifact(this.#kit.ada, artifactId)
    if (found?.result !== "found") return
    const history = await this.#kit.history(artifactId)
    const newest = history[0]
    same([newest?.id, newest?.deleted], [found.artifact.current, false], "the newest entry of the history")
    for (const [index, { id, deleted, basedOn }] of history.entries()) {
      same(basedOn, history[index + 1]?.id ?? null, "what an entry is based on")
      if (deleted) continue
      const manifest = await this.#kit.store.getManifest(artifactId, id)
      same(manifest instanceof Uint8Array, true, "whether a version has its manifest")
      for (const content of this.#versions.get(id) ?? []) await this.#checkFile(artifactId, content)
    }
  }

  async #checkFile(artifactId: string, content: string): Promise<void> {
    const file = await this.#kit.store.getFile(artifactId, this.#kit.id(content))
    if (!file) throw new Error("A file of a version is gone")
    same(this.#marked.has(file.key), false, "whether a file of a version was marked as unused")
    const usable = (await this.#kit.keep([content])).map(({ key }) => key)
    same(usable, [file.key], "a file of an artifact that the person can read")
  }
}
