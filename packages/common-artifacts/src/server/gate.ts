import { ArtifactError } from "../errors.ts"
import { isId, notFound } from "./checks.ts"
import type { ArtifactHost } from "./host.ts"
import type { Access, Action, Caller, Viewer } from "./people.ts"
import { agreed, mayKnow, rightsOf } from "./rights.ts"
import type { AccessibleArtifact, ArtifactRow, Space } from "./store.ts"

/** An artifact as the caller sees it, with your own IDs. */
export interface Artifact extends ArtifactRow {
  access: Access
  /** Opens it in your own app. */
  url: string
}

/** Where files are sent to: a space for a new artifact, or an artifact for its next version. */
export type Destination = { space: string } | { artifact: string }

const WORDS: Record<Action, string> = { read: "see", use: "use", comment: "comment on", write: "change" }

/** Everything about an artifact goes through here first, so that access is asked for each time. */
export class Gate<Context> {
  readonly #host: ArtifactHost<Context>

  constructor(host: ArtifactHost<Context>) {
    this.#host = host
  }

  shown({ artifact, access }: AccessibleArtifact): Artifact {
    return { ...artifact, access: agreed(access), url: this.#host.urlOf(artifact) }
  }

  /** What the viewer may do with it, or `null` if they may not even know that it exists. */
  async #find(viewer: Viewer<Context>, artifactId: string) {
    const found = isId(artifactId) ? await this.#host.store.getArtifact(viewer, artifactId) : null
    if (found?.result !== "deleted") {
      // A database that reads "A1" as "a1" would give people other IDs in the same artifact.
      const isIt = found?.artifact.id === artifactId
      return isIt && rightsOf(viewer, found.access).length > 0 ? found : null
    }
    return mayKnow(viewer, found) ? ("deleted" as const) : null
  }

  /** For reading, or for another action in addition. */
  async open(viewer: Viewer<Context>, artifactId: string, action: Action = "read"): Promise<AccessibleArtifact> {
    const found = await this.#find(viewer, artifactId)
    if (found === "deleted") throw new ArtifactError("gone", "This artifact was deleted.")
    if (!found) throw notFound("artifact")
    if (!rightsOf(viewer, found.access).includes(action)) {
      throw new ArtifactError("not_allowed", `You can see this artifact, but not ${WORDS[action]} it.`)
    }
    return found
  }

  /** `null` if it's deleted already, which only those hear who may know it. */
  async openToDelete(caller: Caller<Context>, artifactId: string): Promise<AccessibleArtifact | null> {
    return (await this.#find(caller, artifactId)) === "deleted" ? null : this.open(caller, artifactId, "write")
  }

  /** One where the caller can create artifacts. */
  async space(caller: Caller<Context>, spaceId: string): Promise<Space> {
    const space = isId(spaceId) ? await this.#host.store.getSpace(caller, spaceId) : null
    if (!space) throw notFound("space")
    if (!space.canPush) throw new ArtifactError("not_allowed", "You can't create artifacts in this space.")
    return space
  }

  /** The scope of its files. An editor of an artifact doesn't have to see its space. */
  async scopeOf(caller: Caller<Context>, to: Destination): Promise<string> {
    if ("artifact" in to) return (await this.open(caller, to.artifact, "write")).artifact.fileScope
    return (await this.space(caller, to.space)).fileScope
  }
}
