import { ArtifactError } from "../errors.ts"
import type { TokenSource } from "./connection.ts"
import type { Fetch } from "./exchange.ts"
import { renewed, type SignedIn } from "./oauth.ts"

export interface SessionOptions {
  fetch: Fetch
  /**
   * Saves new tokens, before they are used for the first time. Many sign-in servers accept each refresh token only once,
   * so losing one signs the person out.
   */
  save(signedIn: SignedIn): Promise<void>
  now?(): number
}

/** So that a token doesn't expire on its way. */
const EARLY = 30_000

/**
 * Keeps a person signed in at one home. Use the same one for all clients of this person, so that two of them never
 * ask for new tokens at once.
 */
export class Session implements TokenSource {
  #signedIn: SignedIn
  #isSaved = true
  #renewing: Promise<void> | undefined
  readonly #options: SessionOptions

  constructor(signedIn: SignedIn, options: SessionOptions) {
    this.#signedIn = signedIn
    this.#options = options
  }

  async token(address: string, rejected?: string): Promise<string> {
    if (address !== this.#signedIn.home) throw new ArtifactError("not_signed_in", "This sign-in is for another home.")
    const { expiresAt = Infinity, accessToken } = this.#signedIn
    const now = this.#options.now?.() ?? Date.now()
    const isOver = accessToken === rejected || expiresAt - EARLY <= now
    if (isOver || !this.#isSaved) {
      this.#renewing ??= this.#renew(now, isOver).finally(() => { this.#renewing = undefined })
      await this.#renewing
    }
    return this.#signedIn.accessToken
  }

  async #renew(now: number, isOver: boolean): Promise<void> {
    if (isOver) {
      this.#signedIn = await renewed(this.#signedIn, this.#options.fetch, now)
      this.#isSaved = false
    }
    await this.#options.save(this.#signedIn)
    this.#isSaved = true
  }
}
