import type { Limits } from "../limits.ts"
import type { CommentStore } from "./comment-store.ts"
import type { FileStore } from "./files.ts"
import type { Action, Person, System } from "./people.ts"
import type { RecordStore } from "./record-store.ts"
import type { ArtifactRow, ArtifactStore } from "./store.ts"

/** What a system gives to the SDK so that it can be a home for artifacts. */
export interface ArtifactHost<Context = unknown> {
  store: ArtifactStore<Context>
  files: FileStore
  /** Leave it out if you have no comments. */
  comments?: CommentStore<Context>
  /** Leave it out if pages can't save anything. */
  data?: RecordStore<Context>
  limits: Limits
  /**
   * How long a request may wait for changes of saved data, from 1 to 50 seconds. 50 if you leave it out. It has to be
   * shorter than what the proxies before your server allow for an answer that hasn't begun.
   */
  longestWaitSeconds?: number
  /**
   * At least 32 random characters, for the IDs of people and agents that others see. If it changes, those IDs change.
   */
  idSecret: string
  /** The full address that opens an artifact in your own app. */
  urlOf(artifact: ArtifactRow): string
  /**
   * Told about errors that nobody else hears of. Over HTTP, those that aren't an `ArtifactError`, because clients get no
   * details of them. Otherwise only files that couldn't be deleted yet, which `cleanUp` tries again.
   */
  onError?(error: unknown, request?: Request): void
  /** For tests. */
  now?(): Date
}

/** Who a token stands for. */
export interface SignIn<Context = unknown> {
  person: Person
  /** The system that the token was made for. */
  system: System
  /** What the token allows. The access to each artifact limits it further. */
  scopes: Action[]
  /** Yours. It becomes `context` of the caller. */
  context?: Context
}

/** What other systems need in addition, over HTTP. */
export interface HttpHost<Context = unknown> extends ArtifactHost<Context> {
  /** Your system's name, as people know it. */
  name: string
  /** The address of the API, such as `https://agents.example.com/common-artifacts/v1`. */
  api: string
  /**
   * Called for every request with an `Authorization` header. The request here has no content. `null` if the token isn't
   * valid, or the person has no access to your system anymore. The SDK works out whether an agent asks.
   */
  authenticate(request: Request): Promise<SignIn<Context> | null>
  /** Tokens that people make in your settings, and OAuth with the address of its protected resource metadata. */
  auth: { token: boolean; oauth?: { resourceMetadata: string } }
  /** What other systems can do beyond reading. Your own code can always do everything. */
  offers: { push: boolean; public: boolean; comments?: boolean; data?: boolean }
}
