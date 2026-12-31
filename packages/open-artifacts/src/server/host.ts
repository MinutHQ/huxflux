import type { FileStore } from "./files.ts"
import type { Action, Person, System } from "./people.ts"
import type { ArtifactRow, ArtifactStore } from "./store.ts"

export interface Limits {
  /** The largest file, in bytes. */
  fileBytes: number
  /** All files of a version together, in bytes. */
  versionBytes: number
  /** Files in a version. */
  files: number
  /** The largest manifest, in bytes, such as 1048576. */
  manifestBytes: number
}

/** What a system gives to the SDK so that it can be a home for artifacts. */
export interface ArtifactHost {
  store: ArtifactStore
  files: FileStore
  limits: Limits
  /**
   * At least 32 random characters, for the IDs of people and agents that others see. If it changes, those IDs change.
   */
  idSecret: string
  /** The full address that opens an artifact in your own app. */
  urlOf(artifact: ArtifactRow): string
  /** For tests. */
  now?(): Date
}

/** Who a token stands for. */
export interface SignIn {
  person: Person
  /** The system that the token was made for. */
  system: System
  /** What the token allows. The access to each artifact limits it further. */
  scopes: Action[]
}

/** What other systems need in addition, over HTTP. */
export interface HttpHost extends ArtifactHost {
  /** Your system's name, as people know it. */
  name: string
  /** The address of the API, such as `https://agents.example.com/open-artifacts/v1`. */
  api: string
  /**
   * Called for every request with an `Authorization` header. The request here has no content. `null` if the token isn't
   * valid, or the person has no access to your system anymore. The SDK works out whether an agent asks.
   */
  authenticate(request: Request): Promise<SignIn | null>
  /** Tokens that people make in your settings, and OAuth with the address of its protected resource metadata. */
  auth: { token: boolean; oauth?: { resourceMetadata: string } }
  /** What other systems can do beyond reading. Your own code can always do everything. */
  offers: { push: boolean; public: boolean }
  /** Told about errors that aren't an `ArtifactError`. Clients get no details of them. */
  onError?(error: unknown, request: Request): void
}
