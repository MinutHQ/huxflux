import type { Collection } from "../format/manifest.ts"
import type { Action, Author, Caller } from "./people.ts"
import { isTheirs } from "./rights.ts"

/** Who asks, and what they may do with the artifact. */
export interface Actor {
  caller: Caller
  rights: Action[]
}

interface Kept {
  by: Author
  isPrivate: boolean
}

export type Verdict = "ok" | "not_allowed" | "not_found"

export function mayAdd({ add = "use" }: Collection, { rights }: Actor): boolean {
  return rights.includes("read") && rights.includes(add)
}

/** An agent never sees what others entered into a private collection, not even what its own person did. */
export function maySee({ see = "all" }: Collection, { caller, rights }: Actor, { by, isPrivate }: Kept): boolean {
  const seesAll = (see === "all" && !isPrivate) || (rights.includes("write") && caller.actingAs === "person")
  return rights.includes("read") && (seesAll || isTheirs(caller, by))
}

/** What someone can't see doesn't exist for them. */
export function mayChange(rules: Collection, actor: Actor, kept: Kept): Verdict {
  if (!maySee(rules, actor, kept)) return "not_found"
  const isOpen = rules.change === "all" && mayAdd(rules, actor)
  return isOpen || isTheirs(actor.caller, kept.by) ? "ok" : "not_allowed"
}

export function mayRemove(rules: Collection, actor: Actor, kept: Kept): Verdict {
  if (!maySee(rules, actor, kept)) return "not_found"
  return actor.rights.includes("write") || isTheirs(actor.caller, kept.by) ? "ok" : "not_allowed"
}
