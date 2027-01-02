import { sha256 } from "../../format/sha256.ts"
import type { CommentRow } from "../comment-store.ts"
import type { RecordRow } from "../record-store.ts"
import type { Artifact } from "../gate.ts"
import type { Action, Agent, Author, Person, Viewer } from "../people.ts"
import { agreed } from "../rights.ts"
import type { Space, VersionRow } from "../store.ts"

const encoder = new TextEncoder()
const EMAIL = /([^\s@<>"'()]+)@[^\s@<>"'()]+/g

/** What other systems never need. Many systems use the address of a person as a name. */
export const withoutEmails = (text: string): string => text.replace(EMAIL, "$1")

/** The same ID in the same artifact, and another one everywhere else. All libraries work it out in this way. */
export function idHere(secret: string, artifact: string, id: string): string {
  const parts = [secret, artifact, id].map((part) => `${encoder.encode(part).length}:${part}`)
  return sha256(encoder.encode(parts.join(""))).slice(0, 24)
}

const isPartOfWord = (letter: string | undefined) => letter !== undefined && /[\p{L}\p{N}]/u.test(letter)

/** Whether an address has this ID in it as a word of its own. */
function names(address: string, id: string): boolean {
  let text = address
  try {
    text = decodeURIComponent(address)
  } catch {
    // Then it's looked at as it is.
  }
  if (id === "") return false
  for (let at = text.indexOf(id); at >= 0; at = text.indexOf(id, at + 1)) {
    if (!isPartOfWord(text[at - 1]) && !isPartOfWord(text[at + id.length])) return true
  }
  return false
}

/** Turns what the functions return into what other systems get. Everything that isn't named here stays inside. */
export class Others {
  readonly #secret: string

  constructor(secret: string) {
    if (secret.length < 32) throw new Error("idSecret: must have at least 32 random characters")
    this.#secret = secret
  }

  personId(artifactId: string, personId: string): string {
    return `p_${idHere(this.#secret, artifactId, personId)}`
  }

  #described({ id = "", name, avatar }: { id?: string; name: string; avatar?: string }) {
    const shown = name === id && !name.includes("@") ? "Someone" : withoutEmails(name)
    const isFine = avatar !== undefined && /^https:\/\//i.test(avatar) && !names(avatar, id) && !/@|%40/.test(avatar)
    return { name: shown, ...(isFine && { avatar }) }
  }

  person(artifactId: string, person: Person) {
    return { id: this.personId(artifactId, person.id), ...this.#described(person) }
  }

  #agent(artifactId: string, agent: Agent) {
    return {
      ...(agent.id !== undefined && { id: `a_${idHere(this.#secret, artifactId, `agent:${agent.id}`)}` }),
      ...this.#described(agent),
      ...(agent.system !== undefined && { system: withoutEmails(agent.system) }),
    }
  }

  by(artifactId: string, { person, agent }: Author) {
    return {
      ...(person && { person: this.person(artifactId, person) }),
      ...(agent && { agent: this.#agent(artifactId, agent) }),
    }
  }

  artifact(artifact: Artifact, viewer: Viewer, scopes: Action[]) {
    const { id, space, title, kind, current, updatedAt, updatedBy, owner, url } = artifact
    const { can, agents, visibleTo } = agreed(artifact.access, viewer ? scopes : ["read"])
    return {
      id, space, title, kind, current,
      updatedAt: updatedAt.toISOString(),
      access: { can, agents, visibleTo },
      updatedBy: this.by(id, updatedBy),
      ...(owner && { owner: this.person(id, owner) }),
      ...(viewer && { me: this.personId(id, viewer.person.id) }),
      url,
    }
  }

  version(artifactId: string, { id, basedOn, by, createdAt, deleted }: VersionRow) {
    const shown = { id, basedOn, by: this.by(artifactId, by), createdAt: createdAt.toISOString() }
    return deleted ? { ...shown, deleted } : shown
  }

  comment(artifactId: string, { id, version, text, place, by, createdAt, editedAt, resolved }: CommentRow) {
    return {
      id, version, text,
      ...(place && { place }),
      by: this.by(artifactId, by),
      createdAt: createdAt.toISOString(),
      ...(editedAt && { editedAt: editedAt.toISOString() }),
      resolved,
    }
  }

  /** A page gets it as well, so there are no pictures. They would tell their server who is looking. */
  record(artifactId: string, { id, value, by, changedBy, rev, createdAt }: RecordRow) {
    return {
      id, value,
      by: this.#plainBy(artifactId, by),
      ...(changedBy && { changedBy: this.#plainBy(artifactId, changedBy) }),
      rev,
      createdAt: createdAt.toISOString(),
    }
  }

  #plainBy(artifactId: string, by: Author) {
    const { person, agent } = this.by(artifactId, by)
    const plain = <Named extends { avatar?: string }>({ avatar: _, ...rest }: Named) => rest
    return { ...(person && { person: plain(person) }), ...(agent && { agent: plain(agent) }) }
  }

  space({ id, name, canPush }: Space) {
    return { id, name: withoutEmails(name), canPush }
  }
}
