import { elsewhere, entered } from "./address.ts"
import type { Home } from "./discover.ts"
import { ConnectionError } from "./errors.ts"
import { ask, described, type Fetch } from "./exchange.ts"
import { Reader, wrongAnswer } from "./untrusted.ts"

/** Where people sign in for a home. It can be another server than the home. */
export interface OAuthServer {
  issuer: string
  signInAt: string
  tokensAt: string
  /** What the token is for. It works nowhere else. */
  resource: string
  knowsMetadataDocuments: boolean
  namesItself: boolean
  canStaySignedIn: boolean
}

const wellKnown = (base: URL, name: string, path: string) => new URL(`/.well-known/${name}${path.replace(/\/+$/, "")}`, base)

async function resourceOf(home: Home, fetch: Fetch): Promise<Reader> {
  const server = entered(home.address)
  const api = new URL(home.api, server)
  const answer = await ask(fetch, new URL("me", api), { method: "GET", signal: AbortSignal.timeout(30_000) })
  await answer.body?.cancel().catch(() => undefined)
  const named = /\bresource_metadata="([^"]+)"/i.exec(answer.headers.get("www-authenticate") ?? "")?.[1]
  const places = named !== undefined
    ? [new URL(named, server)]
    : [wellKnown(server, "oauth-protected-resource", api.pathname), wellKnown(server, "oauth-protected-resource", "")]
  for (const place of places) {
    if (place.origin !== server.origin) throw new ConnectionError("bad_address", "The server names an address that isn't its own.")
    const found = await described(fetch, place)
    if (found === null) continue
    const resource = new Reader(found, server, "resource metadata")
    const id = new URL(resource.text("resource"))
    // Otherwise, this server could get a token that is meant for another one.
    if (id.origin !== server.origin || !`${api.pathname}/`.startsWith(`${id.pathname.replace(/\/*$/, "")}/`)) {
      throw wrongAnswer("The metadata is about another server.")
    }
    return resource
  }
  throw wrongAnswer("It doesn't say where to sign in.")
}

export async function findOAuthServer(home: Home, fetch: Fetch): Promise<OAuthServer> {
  const resource = await resourceOf(home, fetch)
  const [issuer] = resource.texts("authorization_servers")
  if (issuer === undefined) throw wrongAnswer("It doesn't say where to sign in.")
  const server = entered(home.address)
  const base = elsewhere(server, issuer)
  const places = [
    wellKnown(base, "oauth-authorization-server", base.pathname),
    wellKnown(base, "openid-configuration", base.pathname),
    new URL(`${base.pathname.replace(/\/*$/, "")}/.well-known/openid-configuration`, base),
  ]
  for (const place of places) {
    const found = await described(fetch, place)
    if (found === null) continue
    const metadata = new Reader(found, server, "sign-in metadata")
    if (metadata.text("issuer") !== issuer) throw wrongAnswer("The metadata is about another sign-in server.")
    if (!metadata.texts("code_challenge_methods_supported").includes("S256")) {
      throw wrongAnswer("Its sign-in doesn't support PKCE, so it isn't safe.")
    }
    return {
      issuer,
      signInAt: elsewhere(server, metadata.text("authorization_endpoint")).href,
      tokensAt: elsewhere(server, metadata.text("token_endpoint")).href,
      resource: resource.text("resource"),
      knowsMetadataDocuments: metadata.value("client_id_metadata_document_supported") === true,
      namesItself: metadata.value("authorization_response_iss_parameter_supported") === true,
      canStaySignedIn: metadata.texts("scopes_supported").includes("offline_access"),
    }
  }
  throw wrongAnswer("Its sign-in server doesn't describe itself.")
}
