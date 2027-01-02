import { createHash } from "node:crypto"
import { beforeEach, describe, expect, it } from "vitest"

import { HOME, json, Net, why } from "./client.fixture.ts"
import { clientMetadata, finishSignIn, Session, startSignIn, type SignedIn } from "./index.ts"

const ISSUER = "https://login.example/tenant"
const me = { clientId: "https://app.example/client.json", redirectUri: "https://app.example/back" }
const NOW = 1_800_000_000_000

/** A sign-in server on another host. Its tokens work at the home. */
class Login {
  resource: Record<string, unknown> = { resource: `${HOME}/common-artifacts/v1`, authorization_servers: [ISSUER] }
  metadata: Record<string, unknown> = {
    issuer: ISSUER, authorization_endpoint: "https://login.example/authorize?tenant=1", token_endpoint: "https://login.example/token",
    code_challenge_methods_supported: ["S256"], client_id_metadata_document_supported: true,
    authorization_response_iss_parameter_supported: true, scopes_supported: ["offline_access"],
  }
  challenge = 'Bearer resource_metadata="https://memory.example/meta"'
  readonly asked: Record<string, string>[] = []
  tokens: () => Response = () =>
    json({ access_token: `token-${this.asked.length}`, token_type: "Bearer", expires_in: 3600, refresh_token: `refresh-${this.asked.length}` })

  readonly answer = async (request: Request): Promise<Response | undefined> => {
    const { url } = request
    if (url === `${HOME}/meta`) return json(this.resource)
    if (url === "https://login.example/.well-known/oauth-authorization-server/tenant") return json(this.metadata)
    if (url === "https://login.example/token") {
      this.asked.push(Object.fromEntries(new URLSearchParams(await request.text())))
      return this.tokens()
    }
    if (url.startsWith(HOME) && !url.includes(".well-known")) {
      const token = request.headers.get("authorization")
      if (token === `Bearer token-${this.asked.length}`) return json({ id: "p", name: "Ada" })
      return json({ code: "not_signed_in" }, 401, { "www-authenticate": this.challenge })
    }
    return url.startsWith("https://login.example/") ? new Response(null, { status: 404 }) : undefined
  }
}

let net: Net
let login: Login

beforeEach(() => {
  net = new Net()
  login = new Login()
  net.instead = login.answer
})

const start = async () => startSignIn(await net.home(), { fetch: net.fetch, ...me, scopes: ["read", "write"] })
const back = (query: Record<string, string>) => `${me.redirectUri}?${new URLSearchParams(query)}`
const finish = (pending: Parameters<typeof finishSignIn>[0], query: Record<string, string>) =>
  finishSignIn(pending, back(query), { fetch: net.fetch, now: () => NOW })

async function signedIn(): Promise<SignedIn> {
  const { pending } = await start()
  return finish(pending, { code: "c", state: pending.state, iss: ISSUER })
}

describe("signing in", () => {
  it("uses PKCE, and asks for a token that only works for this home", async () => {
    const { address, pending } = await start()
    const { origin, pathname, searchParams } = new URL(address)
    const challenge = createHash("sha256").update(pending.verifier).digest("base64url")
    expect(origin + pathname).toBe("https://login.example/authorize")
    expect(Object.fromEntries(searchParams)).toEqual({
      tenant: "1", response_type: "code", client_id: me.clientId, redirect_uri: me.redirectUri, state: pending.state,
      scope: "artifacts:read artifacts:write offline_access", code_challenge: challenge, code_challenge_method: "S256",
      resource: `${HOME}/common-artifacts/v1`,
    })
    expect(pending.verifier).toHaveLength(43)
    expect((await start()).pending.verifier).not.toBe(pending.verifier)

    const tokens = await finish(JSON.parse(JSON.stringify(pending)), { code: "c", state: pending.state, iss: ISSUER })
    expect(login.asked).toEqual([{
      grant_type: "authorization_code", code: "c", redirect_uri: me.redirectUri, code_verifier: pending.verifier,
      client_id: me.clientId, resource: `${HOME}/common-artifacts/v1`,
    }])
    expect(tokens).toMatchObject({ home: HOME, accessToken: "token-1", refreshToken: "refresh-1", expiresAt: NOW + 3_600_000 })
  })

  it("refuses an answer that wasn't started here, or that comes from another sign-in server", async () => {
    const { pending } = await start()
    const { state } = pending
    expect(await why(finish(pending, { code: "c", state: "other", iss: ISSUER }))).toBe("invalid")
    expect(await why(finish(pending, { code: "c", state, iss: "https://evil.example" }))).toBe("invalid")
    expect(await why(finish(pending, { code: "c", state }))).toBe("invalid")
    expect(await why(finish(pending, { error: "access_denied", state, iss: ISSUER }))).toBe("not_signed_in")
    expect(login.asked).toEqual([])
    login.tokens = () => new Response("no", { status: 400 })
    expect(await why(finish(pending, { code: "c", state, iss: ISSUER }))).toBe("not_signed_in")
    login.tokens = () => json({ access_token: "a", token_type: "DPoP" })
    expect(await why(finish(pending, { code: "c", state, iss: ISSUER }))).toBe("wrong_answer")
    login.tokens = () => new Response(null, { status: 307, headers: { location: "https://evil.example" } })
    expect(await why(finish(pending, { code: "c", state, iss: ISSUER }))).toBe("redirected")
  })

  it("refuses servers that describe something else, or that aren't safe", async () => {
    const right = { ...login.metadata }
    const wrong: [Record<string, unknown>, string][] = [
      [{ issuer: "https://login.example/other" }, "wrong_answer"],
      [{ code_challenge_methods_supported: ["plain"] }, "wrong_answer"],
      [{ code_challenge_methods_supported: undefined }, "wrong_answer"],
      [{ token_endpoint: "http://login.example/token" }, "bad_address"],
      [{ authorization_endpoint: "javascript:alert(1)" }, "bad_address"],
      [{ token_endpoint: "https://10.0.0.1/" }, "bad_address"],
      [{ client_id_metadata_document_supported: false }, "not_allowed"],
    ]
    for (const [change, expected] of wrong) {
      login.metadata = { ...right, ...change }
      expect(await why(start()), JSON.stringify(change)).toBe(expected)
    }
    login.metadata = right
    for (const resource of ["https://other.example/", `${HOME}/common-artifacts/v11`, `${HOME}/common`]) {
      login.resource = { resource, authorization_servers: [ISSUER] }
      expect(await why(start()), resource).toBe("wrong_answer")
    }
    login.resource = { resource: HOME, authorization_servers: ["https://192.168.0.1/"] }
    expect(await why(start())).toBe("bad_address")
    login.challenge = 'Bearer resource_metadata="https://evil.example/meta"'
    expect(await why(start())).toBe("bad_address")
    expect(net.seen.every(({ token }) => token === null)).toBe(true)
  })

  it("can use an ID from the home instead of a document", async () => {
    login.metadata.client_id_metadata_document_supported = false
    const { address } = await startSignIn(await net.home(), { fetch: net.fetch, ...me, clientId: "given-7", scopes: ["read"] })
    expect(new URL(address).searchParams.get("client_id")).toBe("given-7")
    expect(clientMetadata({ clientId: me.clientId, name: "App", redirectUris: [me.redirectUri] })).toMatchObject({
      client_id: me.clientId, client_name: "App", redirect_uris: [me.redirectUri], token_endpoint_auth_method: "none",
    })
    expect(() => clientMetadata({ clientId: "http://app.example/a", name: "App", redirectUris: [] })).toThrow("clientId")
  })
})

describe("a session", () => {
  async function newSession(save = async (_: SignedIn) => {}) {
    const clock = { now: NOW }
    const session = new Session(await signedIn(), { fetch: net.fetch, save, now: () => clock.now })
    return { clock, session, client: await net.client({ token: session }) }
  }

  it("gets a new token once if the old one is over, also for many requests at once", async () => {
    const saved: (string | undefined)[] = []
    const { clock, client } = await newSession(async ({ refreshToken }) => { saved.push(refreshToken) })
    await client.me()
    expect(login.asked).toHaveLength(1)
    clock.now += 3_590_000
    await Promise.all([client.me(), client.me(), client.me()])
    expect(login.asked.slice(1)).toEqual([
      { grant_type: "refresh_token", refresh_token: "refresh-1", client_id: me.clientId, resource: `${HOME}/common-artifacts/v1` },
    ])
    expect(saved).toEqual(["refresh-2"])
    login.asked.push({})
    login.tokens = () => json({ access_token: `token-${login.asked.length}`, token_type: "bearer" })
    await client.me()
    expect(saved).toEqual(["refresh-2", "refresh-2"])
  })

  it("uses no token that couldn't be saved, and doesn't lose it either", async () => {
    let isBroken = true
    const { clock, client } = await newSession(async () => { if (isBroken) throw new Error("disk full") })
    clock.now += 3_600_000
    await expect(client.me()).rejects.toThrow("disk full")
    const tokensSeen = net.seen.map(({ token }) => token)
    expect(tokensSeen).not.toContain("Bearer token-2")
    isBroken = false
    await client.me()
    expect(login.asked).toHaveLength(2)
  })

  it("ends if the sign-in is over, and never gives its token to another home", async () => {
    const { clock, client, session } = await newSession()
    expect(await session.token(HOME)).toBe("token-1")
    expect(await why(session.token("https://other.example"))).toBe("not_signed_in")
    clock.now += 3_600_000
    login.tokens = () => json({ error: "invalid_grant" }, 400)
    expect(await why(client.me())).toBe("not_signed_in")
    login.tokens = () => new Response(null, { status: 503 })
    expect(await why(client.me())).toBe("unreachable")
  })
})
