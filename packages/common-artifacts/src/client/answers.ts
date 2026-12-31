import type { Action, Author, Person } from "../server/people.ts"
import type { Page } from "../server/store.ts"
import { Reader } from "./untrusted.ts"

export interface RemoteSpace {
  id: string
  name: string
  canPush: boolean
}

/** An artifact at its home, as this person may see it right now. All texts come from others. */
export interface RemoteArtifact {
  id: string
  space?: string
  title: string
  kind: string
  /** The ID of the current version. */
  current: string
  updatedAt: Date
  /** Whose version is the current one. Show both if there is an agent and a person. */
  updatedBy?: Author
  access: { can: Action[]; agents: Action[]; visibleTo: "private" | "shared" | "public" }
  owner?: Person
  /** The ID that this person has in this artifact. */
  me?: string
  /** Opens it at its home. */
  url?: string
  /** For `refresh`. */
  tag?: string
}

export interface RemoteVersion {
  id: string
  basedOn: string | null
  by?: Author
  createdAt: Date
  deleted: boolean
}

export function pageOf<Item>(value: unknown, server: URL, what: string, read: (item: Reader) => Item): Page<Item> {
  const page = new Reader(value, server, what)
  return { items: page.list("items", read), ...(page.has("next") && { next: page.text("next") }) }
}

export const spaceOf = (space: Reader): RemoteSpace =>
  ({ id: space.id(), name: space.text("name"), canPush: space.value("canPush") === true })

export function artifactOf(row: Reader): RemoteArtifact {
  const access = row.inner("access")
  const can = access.actions("can")
  const visibleTo = (["shared", "public"] as const).find((who) => access.value("visibleTo") === who) ?? "private"
  const [updatedBy, url] = [row.author("updatedBy"), row.link("url")]
  return {
    id: row.id(),
    ...(row.has("space") && { space: row.id("space") }),
    title: row.text("title"),
    kind: row.text("kind"),
    current: row.hash("current"),
    updatedAt: row.time("updatedAt"),
    ...(updatedBy && { updatedBy }),
    access: { can, agents: access.actions("agents").filter((action) => can.includes(action)), visibleTo },
    ...(row.has("owner") && { owner: row.inner("owner").person() }),
    ...(row.has("me") && { me: row.id("me") }),
    ...(url !== undefined && { url }),
  }
}

export function versionOf(row: Reader): RemoteVersion {
  const by = row.author("by")
  return {
    id: row.hash("id"),
    basedOn: row.has("basedOn") ? row.hash("basedOn") : null,
    ...(by && { by }),
    createdAt: row.time("createdAt"),
    deleted: row.value("deleted") === true,
  }
}

/** "Report agent, on behalf of Ada". What an agent did is never shown as if the person had done it. */
export function nameOf({ person, agent }: Author): string {
  if (agent && person) return `${agent.name}, on behalf of ${person.name}`
  return agent?.name ?? person?.name ?? "Someone"
}
