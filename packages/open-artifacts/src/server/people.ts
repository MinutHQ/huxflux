/** What someone may do. `use` is working with a page, such as voting, and never changes the artifact. */
export type Action = "read" | "use" | "comment" | "write"

export interface Person {
  /** Your own ID, which never changes. Others only get one that is made from it for a single artifact. */
  id: string
  name: string
  /** A full address. */
  avatar?: string
}

export interface Agent {
  /** Your own ID, only for agents that your system knows itself. */
  id?: string
  name: string
  avatar?: string
  /** The name of the other system that it belongs to. */
  system?: string
}

/** Another system that this person has connected, such as the application a token was made for. */
export interface System {
  id: string
  /** As the person has connected it, never what a request claims. */
  name: string
}

interface CallerBase {
  /** With an agent, the person who asked for the work. */
  person: Person
  /** The system that the request came from. Missing if your own code calls a function. */
  system?: System
}

/** Who asks. An agent never gets more than the person it works for. */
export type Caller =
  | (CallerBase & { actingAs: "person" })
  | (CallerBase & { actingAs: "agent"; agent: Agent })

/** `null` is someone who hasn't signed in, which only happens if you offer `public`. */
export type Viewer = Caller | null

/** Who did something. At least one of the two is there. */
export interface Author {
  person?: Person
  agent?: Agent
}

/** What a viewer may do with one artifact. */
export interface Access {
  /** What the person may do, also if an agent asks. */
  can: Action[]
  /**
   * What agents of this person may do. If the caller has a `system`, answer for agents of that system. Otherwise,
   * answer for your own. Whatever isn't in `can` is ignored.
   */
  agents: Action[]
  visibleTo: "private" | "shared" | "public"
  /** Needs `write` too. Say no if, for example, only the owner may do it. */
  mayDelete: { artifact: boolean; versions: boolean }
}
