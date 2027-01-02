import { createEditing } from "@common-artifacts/editing"
import { createArtifacts, type Action, type Author, type Caller } from "@common-artifacts/sdk/server"
import { memoryHost } from "@common-artifacts/sdk/testing"

import { changed } from "./agent.ts"
import { AT_FIRST, type Sample } from "./samples.ts"

export const PEOPLE = [
  { id: "ada", name: "Ada" },
  { id: "grace", name: "Grace" },
  { id: "linus", name: "Linus" },
]
const SPACE = "team"
const ALL: Action[] = ["read", "use", "comment", "write"]
const AGENT = { name: "Helper" }

const nameOf = ({ agent, person }: Author) => (agent ? `${agent.name}, for ${person?.name ?? "nobody"}` : (person?.name ?? ""))

/** The whole system behind the API: who there is, where artifacts are kept, and who may edit them. In memory. */
export class Home {
  readonly #host = memoryHost({ spaces: [{ id: SPACE, name: "Team", fileScope: SPACE, members: PEOPLE.map((one) => one.id) }] })
  readonly artifacts = createArtifacts(this.#host)
  readonly editing = createEditing({ artifacts: this.artifacts, timing: { pauseMs: 8000 } })

  async begin(): Promise<void> {
    const [caller] = PEOPLE.map((person): Caller => ({ actingAs: "person", person }))
    for (const sample of AT_FIRST) await this.create(caller!, sample)
  }

  async create(caller: Caller, { files, ...rest }: Sample) {
    const packed = Object.entries(files).map(([path, content]) => ({ path, content }))
    const { artifact } = await this.artifacts.publish(caller, { space: SPACE, ...rest, files: packed })
    for (const { id } of PEOPLE) if (id !== caller.person.id) this.#host.store.share(artifact.id, id, ALL, ALL)
    return this.#shown(artifact)
  }

  #shown({ id, title, kind, current, updatedAt, updatedBy }: Awaited<ReturnType<typeof this.artifacts.get>>) {
    return { id, title, kind, version: current, updatedAt, updatedBy: nameOf(updatedBy) }
  }

  async list(caller: Caller) {
    return (await this.artifacts.list(caller)).items.map((artifact) => this.#shown(artifact))
  }

  async get(caller: Caller, id: string) {
    return this.#shown(await this.artifacts.get(caller, id))
  }

  async versions(caller: Caller, id: string) {
    const { items } = await this.artifacts.listVersions(caller, id, { limit: 50 })
    return items.map((one) => ({ id: one.id, by: nameOf(one.by), isAgent: one.by.agent !== undefined, createdAt: one.createdAt }))
  }

  async #read(caller: Caller, id: string, version: string) {
    const { manifest } = await this.artifacts.readVersion(caller, id, version)
    const entry = manifest.files.find(({ path }) => path === manifest.entry)
    if (!entry) throw new Error("A manifest without its entry was let in.")
    const source = await new Response(await (await this.artifacts.openFile(caller, id, entry.sha256)).read()).text()
    const publish = (by: Caller, content: string, basedOn: string) => {
      const { format: _format, madeBy: _madeBy, files, ...fields } = manifest
      const next = files.map((file) => (file === entry ? { path: file.path, type: file.type, content } : file))
      return this.editing.publish(by, { ...fields, artifact: id, basedOn, files: next })
    }
    return { manifest, source, publish }
  }

  /** What an agent does: it reads the version of now, works for a while, and publishes. People go on meanwhile. */
  async askAgent(person: Caller, id: string, workMs: number): Promise<void> {
    await this.editing.save(id)
    const caller: Caller = { actingAs: "agent", agent: AGENT, person: person.person }
    const { current } = await this.artifacts.get(caller, id)
    const { manifest, source, publish } = await this.#read(caller, id, current)
    await new Promise((resolve) => setTimeout(resolve, workMs))
    await publish(caller, changed(source, manifest.kind), current)
  }

  /** As a new version, so nothing is lost. */
  async restore(caller: Caller, id: string, version: string): Promise<void> {
    await this.editing.save(id)
    const { current } = await this.artifacts.get(caller, id)
    const { source } = await this.#read(caller, id, version)
    await (await this.#read(caller, id, current)).publish(caller, source, current)
  }
}
