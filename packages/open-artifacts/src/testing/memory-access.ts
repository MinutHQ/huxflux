import type { Access, Action, Author, Caller, Person, Viewer } from "../server/people.ts"
import type { ArtifactRow, NewVersion, Refused, Space, VersionRow } from "../server/store.ts"
import type { StoredFile } from "../server/files.ts"

export interface MemorySpace {
  id: string
  name: string
  fileScope: string
  /** IDs of people. */
  members: string[]
}

interface Share {
  can: Action[]
  /** For agents of other systems. */
  agents: Action[]
}

export interface VersionContent {
  manifest: Uint8Array
  files: StoredFile[]
}

export interface Entry {
  row: ArtifactRow
  owner: Person
  createdBy: Author
  pushedFrom: string | undefined
  isPublic: boolean
  shares: Map<string, Share>
  history: VersionRow[]
  /** By version. `null` for a deleted one. */
  contents: Map<string, VersionContent | null>
  /** Grows with each change of any artifact, for the order of the list. */
  changed: number
}

const ALL: Action[] = ["read", "use", "comment", "write"]

export const toSpace = ({ id, name, fileScope }: MemorySpace): Space => ({ id, name, fileScope, canPush: true })

export const currentOf = ({ id, title, kind, by, createdAt }: NewVersion) =>
  ({ current: id, title, kind, updatedBy: by, updatedAt: createdAt })

export const mayRead = (viewer: Viewer, access: Access): boolean =>
  access.can.includes("read") && (viewer?.actingAs !== "agent" || access.agents.includes("read"))

/** Changing needs `write`, and deleting something in addition. */
export function refusalOf(caller: Caller, access: Access, mayAlso = true): Refused | undefined {
  if (!mayRead(caller, access)) return { result: "not_found" }
  const mayWrite = access.can.includes("write") && (caller.actingAs !== "agent" || access.agents.includes("write"))
  return mayWrite && mayAlso ? undefined : { result: "not_allowed" }
}

export function accessOf(entry: Entry, viewer: Viewer): Access {
  const isOwner = viewer?.person.id === entry.owner.id
  const share = viewer ? entry.shares.get(viewer.person.id) : undefined
  const forEveryone: Action[] = entry.isPublic ? ["read"] : []
  const can = isOwner ? ALL : (share?.can ?? forEveryone)
  // An artifact starts closed to agents of other systems, except of the one that pushed it.
  const isOpenToAgents = viewer?.system === undefined || (isOwner && viewer.system.id === entry.pushedFrom)
  return {
    can: [...can],
    agents: isOpenToAgents ? [...can] : (share?.agents ?? []),
    visibleTo: entry.isPublic ? "public" : entry.shares.size > 0 ? "shared" : "private",
    mayDelete: { artifact: isOwner, versions: isOwner },
  }
}
