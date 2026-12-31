import { ArtifactError } from "../errors.ts"
import { sha256 } from "../format/sha256.ts"
import type { Action } from "../server/people.ts"
import { entered } from "./address.ts"
import type { Home } from "./discover.ts"
import { ConnectionError } from "./errors.ts"
import { ask, bytesOf, isRedirect, jsonOf, type Fetch } from "./exchange.ts"
import { findOAuthServer } from "./oauth-server.ts"
import { Reader, wrongAnswer } from "./untrusted.ts"

export interface ClientDescription {
  /** The https address where you serve this document. It's your ID everywhere. */
  clientId: string
  /** Shown to people when they sign in. */
  name: string
  redirectUris: string[]
  website?: string
  logo?: string
}

/** The document that tells home servers who you are, so that nobody has to register you. Serve it as JSON at `clientId`. */
export function clientMetadata({ clientId, name, redirectUris, website, logo }: ClientDescription): Record<string, unknown> {
  if (!isDocument(clientId)) throw new Error("clientId: must be an https address with a path, where this document is")
  return {
    client_id: clientId,
    client_name: name,
    redirect_uris: redirectUris,
    ...(website !== undefined && { client_uri: website }),
    ...(logo !== undefined && { logo_uri: logo }),
    grant_types: ["authorization_code", "refresh_token"],
    response_types: ["code"],
    token_endpoint_auth_method: "none",
  }
}

function isDocument(clientId: string): boolean {
  if (!URL.canParse(clientId)) return false
  const { protocol, pathname, hash } = new URL(clientId)
  return protocol === "https:" && pathname !== "/" && hash === ""
}

interface Grant {
  /** The address of the home. The token goes nowhere else. */
  home: string
  clientId: string
  tokensAt: string
  resource: string
}

/** Keep it on the side of the server, for the browser that has started the sign-in. It's secret. */
export interface PendingSignIn extends Grant {
  state: string
  verifier: string
  redirectUri: string
  issuer: string
  namesItself: boolean
  scopes: string[]
}

/** Secret. Plain data, so you can save it. */
export interface SignedIn extends Grant {
  accessToken: string
  refreshToken?: string
  /** In milliseconds since 1970. */
  expiresAt?: number
  scopes: string[]
}

export interface SignInOptions {
  fetch: Fetch
  /** The address of your `clientMetadata`, or an ID that the home has given you. */
  clientId: string
  redirectUri: string
  /** Ask only for what you need. */
  scopes: Action[]
}

const base64Url = (bytes: Uint8Array) =>
  btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "")
const secret = () => base64Url(crypto.getRandomValues(new Uint8Array(32)))
const challengeOf = (verifier: string) => {
  const digest = sha256(new TextEncoder().encode(verifier))
  return base64Url(Uint8Array.from(digest.match(/../g) ?? [], (byte) => parseInt(byte, 16)))
}

/** Send the person to `address`, and keep `pending` until they come back. */
export async function startSignIn(
  home: Home,
  { fetch, clientId, redirectUri, scopes: actions }: SignInOptions,
): Promise<{ address: string; pending: PendingSignIn }> {
  const server = await findOAuthServer(home, fetch)
  if (isDocument(clientId) && !server.knowsMetadataDocuments) {
    throw new ArtifactError("not_allowed", "This home doesn't know new clients. It has to give you an ID, or the person makes a token there.")
  }
  const scopes = [...actions.map((action) => `artifacts:${action}`), ...(server.canStaySignedIn ? ["offline_access"] : [])]
  const { issuer, tokensAt, resource, namesItself } = server
  const pending: PendingSignIn = {
    home: entered(home.address).origin, clientId, tokensAt, resource,
    state: secret(), verifier: secret(), redirectUri, issuer, namesItself, scopes,
  }
  const address = new URL(server.signInAt)
  const query = {
    response_type: "code", client_id: clientId, redirect_uri: redirectUri, scope: scopes.join(" "), state: pending.state,
    code_challenge: challengeOf(pending.verifier), code_challenge_method: "S256", resource,
  }
  for (const [name, value] of Object.entries(query)) address.searchParams.set(name, value)
  return { address: address.href, pending }
}

/** `cameBackTo` is the full address that the person's browser was sent back to. */
export async function finishSignIn(
  pending: PendingSignIn,
  cameBackTo: string,
  { fetch, now = Date.now }: { fetch: Fetch; now?: () => number },
): Promise<SignedIn> {
  const answer = new URL(cameBackTo).searchParams
  if (answer.get("state") !== pending.state) throw new ArtifactError("invalid", "This isn't the sign-in that was started here.")
  const issuer = answer.get("iss")
  // Another sign-in server may try to get the code of this one.
  if (issuer === null ? pending.namesItself : issuer !== pending.issuer) {
    throw new ArtifactError("invalid", "The answer comes from another sign-in server.")
  }
  const code = answer.get("code")
  if (code === null) throw new ArtifactError("not_signed_in", "The sign-in was stopped or refused.")
  return requestTokens(pending, fetch, now(), pending.scopes, {
    grant_type: "authorization_code", code, redirect_uri: pending.redirectUri, code_verifier: pending.verifier,
  })
}

async function requestTokens(
  { home, clientId, tokensAt, resource }: Grant,
  fetch: Fetch,
  now: number,
  scopes: string[],
  fields: Record<string, string>,
): Promise<SignedIn> {
  const response = await ask(fetch, new URL(tokensAt), {
    method: "POST",
    headers: { accept: "application/json", "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({ ...fields, client_id: clientId, resource }).toString(),
    signal: AbortSignal.timeout(30_000),
  })
  if (isRedirect(response)) throw new ConnectionError("redirected", "The sign-in server sends to another address, which isn't allowed.")
  if (response.status >= 500 || response.status === 429) throw new ConnectionError("unreachable", "The sign-in server has a problem right now.")
  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined)
    throw new ArtifactError("not_signed_in", "The sign-in isn't valid anymore. Sign in again.")
  }
  const tokens = new Reader(jsonOf(await bytesOf(response, 1 << 20)), new URL(home), "tokens")
  if (tokens.text("token_type").toLowerCase() !== "bearer") throw wrongAnswer("It has another type of token.")
  const seconds = tokens.value("expires_in")
  return {
    home, clientId, tokensAt, resource,
    accessToken: tokens.text("access_token"),
    ...(tokens.has("refresh_token") && { refreshToken: tokens.text("refresh_token") }),
    ...(typeof seconds === "number" && seconds > 0 && { expiresAt: now + seconds * 1000 }),
    scopes: tokens.has("scope") ? tokens.text("scope").split(" ") : scopes,
  }
}

/** Gets new tokens. A sign-in server may send no new refresh token, and then the old one stays. */
export async function renewed(signedIn: SignedIn, fetch: Fetch, now: number): Promise<SignedIn> {
  const { refreshToken, scopes } = signedIn
  if (refreshToken === undefined) throw new ArtifactError("not_signed_in", "The sign-in has expired. Sign in again.")
  const next = await requestTokens(signedIn, fetch, now, scopes, { grant_type: "refresh_token", refresh_token: refreshToken })
  return { refreshToken, ...next }
}
