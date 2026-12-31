import type { Access, Action, Agent, Author, Caller, Person, Viewer } from "./people.ts"
import type { DeletedArtifact } from "./store.ts"

const ACTIONS: readonly Action[] = ["read", "use", "comment", "write"]

/** Without `read`, nothing else is worth anything. */
const both = (some: Action[], others: Action[]): Action[] => {
  const shared = ACTIONS.filter((action) => some.includes(action) && others.includes(action))
  return shared.includes("read") ? shared : []
}

/** An agent never gets more than its person, whatever the home says. */
export function agreed(access: Access, scopes: Action[] = [...ACTIONS]): Access {
  const can = both(access.can, scopes)
  return { ...access, can, agents: both(can, access.agents) }
}

/**
 * What `access.agents` is until someone changes it, for agents of a system that asks. `isPushedByThem` is whether
 * this system pushed the artifact for this person.
 */
export const agentsAtFirst = (can: Action[], isPushedByThem: boolean): Action[] => (isPushedByThem ? both(can, ["read", "write"]) : [])

/** What this viewer may do themselves. */
export function rightsOf(viewer: Viewer, access: Access): Action[] {
  const { can, agents, visibleTo } = agreed(access, viewer?.scopes)
  if (viewer === null) return visibleTo === "public" && can.length > 0 ? ["read"] : []
  return viewer.actingAs === "person" ? can : agents
}

/** What agents did for a person counts as the person's own, but not the other way round. */
export const isTheirs = (caller: Caller, { person, agent }: Author): boolean =>
  person?.id === caller.person.id && (caller.actingAs === "person" || agent !== undefined)

/**
 * Whether someone may hear that an artifact was deleted. An agent only does if one worked on it for the same person,
 * because it may never have been allowed to see it.
 */
export function mayKnow(viewer: Viewer, { createdBy, deletedBy }: DeletedArtifact): boolean {
  if (viewer === null) return false
  return isTheirs(viewer, createdBy) || isTheirs(viewer, deletedBy)
}

const personOf = ({ id, name, avatar }: Person): Person => ({ id, name, ...(avatar !== undefined && { avatar }) })

const agentOf = ({ id, name, avatar, system }: Agent): Agent => ({
  ...(id !== undefined && { id }),
  name,
  ...(avatar !== undefined && { avatar }),
  ...(system !== undefined && { system }),
})

/** Only what is known about them, so that nothing else of the caller gets saved with a version. */
export const authorOf = (caller: Caller): Author =>
  caller.actingAs === "agent"
    ? { person: personOf(caller.person), agent: agentOf(caller.agent) }
    : { person: personOf(caller.person) }
