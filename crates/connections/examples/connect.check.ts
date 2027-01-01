// Signs in with the official clients of MCP, and with an ordinary OAuth library for A2A. `tests/sdk.rs` plays the user.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { setTimeout as sleep } from "node:timers/promises";
import { SendMessageRequest, TaskState } from "@a2a-js/sdk";
import { ClientFactory, RestTransportFactory } from "@a2a-js/sdk/client";
import { Client, StreamableHTTPClientTransport, UnauthorizedError } from "@modelcontextprotocol/client";
import type { OAuthClientProvider, StoredOAuthClientInformation, StoredOAuthTokens } from "@modelcontextprotocol/client";
import type { OAuthClientProvider as OldClientProvider } from "@modelcontextprotocol/sdk/client/auth.js";
import { UnauthorizedError as OldUnauthorizedError } from "@modelcontextprotocol/sdk/client/auth.js";
import { Client as OldClient } from "@modelcontextprotocol/sdk/client/index.js";
import { StreamableHTTPClientTransport as OldTransport } from "@modelcontextprotocol/sdk/client/streamableHttp.js";
import * as oauth from "oauth4webapi";

const { HUXFLUX_URL = "", HUXFLUX_USER = "", HUXFLUX_DOCUMENT = "" } = process.env;
const redirect = "http://127.0.0.1:4711/back";
const about = { name: "check", version: "1.0.0" };

/** The browser of the user, who types what the page shows into an app. Returns where it ends up. */
async function browse(address: URL): Promise<URL> {
  let [at, isTyped] = [address, false];
  for (;;) {
    const page = await fetch(at, { redirect: "manual" });
    const next = page.headers.get("location");
    if (next) {
      const to = new URL(next, at);
      if (to.origin !== at.origin) return to;
      at = to;
      continue;
    }
    const text = await page.text();
    assert.equal(page.status, 200, text);
    const code = /<strong>(\w+)<\/strong>/.exec(text)?.[1];
    if (code && !isTyped) {
      isTyped = true;
      assert.equal((await fetch(`${HUXFLUX_USER}/${code}`, { method: "POST" })).status, 200);
    }
    await sleep(20);
  }
}

interface Kept {
  client?: StoredOAuthClientInformation;
  tokens?: StoredOAuthTokens;
  verifier?: string;
  state: string;
  back?: URL;
}

/** What the SDK wants a program to keep. */
function provider(document?: string) {
  const kept: Kept = { state: randomUUID() };
  const keeper: OAuthClientProvider = {
    redirectUrl: redirect,
    clientMetadataUrl: document,
    clientMetadata: { client_name: "Helper", redirect_uris: [redirect], token_endpoint_auth_method: "none" },
    state: () => kept.state,
    clientInformation: () => kept.client,
    saveClientInformation: (client) => void (kept.client = client),
    tokens: () => kept.tokens,
    saveTokens: (tokens) => void (kept.tokens = tokens),
    redirectToAuthorization: async (address) => void (kept.back = await browse(address)),
    saveCodeVerifier: (verifier) => void (kept.verifier = verifier),
    codeVerifier: () => kept.verifier ?? "",
  };
  return { kept, keeper };
}

const address = new URL("/mcp", HUXFLUX_URL);
for (const document of [HUXFLUX_DOCUMENT, undefined]) {
  const { kept, keeper } = provider(document);
  const connect = async () => {
    const client = new Client(about, { versionNegotiation: { mode: "auto" } });
    const transport = new StreamableHTTPClientTransport(address, { authProvider: keeper });
    return { client, transport, done: client.connect(transport) };
  };
  const first = await connect();
  await assert.rejects(first.done, UnauthorizedError);
  assert.equal(kept.back?.searchParams.get("state"), kept.state);
  await first.transport.finishAuth(kept.back?.searchParams ?? new URLSearchParams());
  assert.equal(kept.client?.client_id === HUXFLUX_DOCUMENT, document !== undefined);
  const { client, done } = await connect();
  await done;
  assert.ok((await client.listTools()).tools.some((tool) => tool.name === "start_work"));
  // It renews its access by itself.
  assert.ok(kept.tokens);
  const before = kept.tokens.refresh_token;
  kept.tokens = { ...kept.tokens, access_token: "ended" };
  const again = await connect();
  await again.done;
  assert.notEqual(kept.tokens.refresh_token, before);
  await client.close();
  await again.client.close();
}

const old = provider();
const oldTransport = () => new OldTransport(address, { authProvider: old.keeper as OldClientProvider });
const waiting = oldTransport();
await assert.rejects(new OldClient(about).connect(waiting), OldUnauthorizedError);
await waiting.finishAuth(old.kept.back?.searchParams.get("code") ?? "");
const oldClient = new OldClient(about);
await oldClient.connect(oldTransport());
assert.ok((await oldClient.listTools()).tools.length > 0);
await oldClient.close();

// The card of A2A says all that an ordinary library needs.
const card = await (await fetch(new URL("/.well-known/agent-card.json", HUXFLUX_URL))).json();
const scheme = card.securitySchemes.connect.oauth2SecurityScheme;
const scope = Object.keys(scheme.flows.authorizationCode.scopes).join(" ");
const issuer = new URL(new URL(scheme.oauth2MetadataUrl).origin);
const insecure = { [oauth.allowInsecureRequests]: true };
const server = await oauth.processDiscoveryResponse(
  issuer,
  await oauth.discoveryRequest(issuer, { algorithm: "oauth2", ...insecure }),
);
assert.equal(server.authorization_endpoint, scheme.flows.authorizationCode.authorizationUrl);
const me = { client_id: HUXFLUX_DOCUMENT };
const [verifier, state] = [oauth.generateRandomCodeVerifier(), oauth.generateRandomState()];
const start = new URL(server.authorization_endpoint ?? "");
start.search = new URLSearchParams({
  client_id: me.client_id, redirect_uri: redirect, response_type: "code", scope, state,
  code_challenge: await oauth.calculatePKCECodeChallenge(verifier), code_challenge_method: "S256",
}).toString();
const answer = oauth.validateAuthResponse(server, me, await browse(start), state);
const traded = await oauth.authorizationCodeGrantRequest(server, me, oauth.None(), answer, redirect, verifier, insecure);
let tokens = await oauth.processAuthorizationCodeResponse(server, me, traded);
const renewed = await oauth.refreshTokenGrantRequest(server, me, oauth.None(), tokens.refresh_token ?? "", insecure);
tokens = await oauth.processRefreshTokenResponse(server, me, renewed);

const withToken: typeof fetch = (input, init) => {
  const headers = new Headers(init?.headers);
  headers.set("authorization", `Bearer ${tokens.access_token}`);
  return fetch(input, { ...init, headers });
};
const factory = new ClientFactory({ transports: [new RestTransportFactory({ fetchImpl: withToken })] });
const a2aClient = await factory.createFromUrl(HUXFLUX_URL);
const message = { messageId: randomUUID(), role: "ROLE_USER", parts: [{ text: "hello" }] };
const task = await a2aClient.sendMessage(SendMessageRequest.fromJSON({ message }));
assert.ok("status" in task && task.status?.state === TaskState.TASK_STATE_COMPLETED);

const signOut = await oauth.revocationRequest(server, me, oauth.None(), tokens.access_token, insecure);
await oauth.processRevocationResponse(signOut);
await assert.rejects(a2aClient.getTask({ tenant: "", id: task.id }));
console.info("connected");
