import { ArtifactError } from "../../errors.ts"
import { plainText } from "../checks.ts"
import type { HttpHost, SignIn } from "../host.ts"
import type { Action, Caller, Viewer } from "../people.ts"

const LONGEST_NAME = 200

export interface Asking<Context> {
  viewer: Viewer<Context>
  scopes: Action[]
}

/** A claim of the client, so it only gets shown, together with the system that really asks. */
function agentName(request: Request): string | undefined {
  const claimed = request.headers.get("common-artifacts-agent")
  if (claimed === null) return undefined
  try {
    // Invisible letters can make a name look like another one.
    return plainText(decodeURIComponent(claimed).replace(/\p{Cf}/gu, "")).slice(0, LONGEST_NAME) || undefined
  } catch {
    throw new ArtifactError("invalid", "Common-Artifacts-Agent: must be UTF-8 with percent-encoding")
  }
}

function callerOf<Context>(request: Request, signIn: SignIn<Context>): Caller<Context> {
  const { person, system, scopes } = signIn
  const base = { person, system, scopes, ...("context" in signIn && { context: signIn.context as Context }) }
  const audience = request.headers.get("common-artifacts-for") ?? "agent"
  if (audience === "person") return { ...base, actingAs: "person" }
  if (audience !== "agent") throw new ArtifactError("invalid", 'Common-Artifacts-For: must be "person" or "agent"')
  return { ...base, actingAs: "agent", agent: { name: agentName(request) ?? system.name, system: system.name } }
}

/** `null` if the request has no token, or a wrong one. */
export async function askingFor<Context>(request: Request, host: HttpHost<Context>): Promise<Asking<Context> | null> {
  if (!request.headers.has("authorization")) return null
  const { url, method, headers, signal } = request
  const signIn = await host.authenticate(new Request(url, { method, headers, signal }))
  return signIn && { viewer: callerOf(request, signIn), scopes: signIn.scopes }
}

export function challenge({ auth }: HttpHost, hadToken: boolean, scope?: Action): string {
  const error = scope ? "insufficient_scope" : hadToken ? "invalid_token" : undefined
  const parts = [
    ...(error ? [`error="${error}"`] : []),
    ...(scope ? [`scope="artifacts:${scope}"`] : []),
    ...(auth.oauth ? [`resource_metadata="${auth.oauth.resourceMetadata}"`] : []),
  ]
  return ["Bearer", parts.join(", ")].join(" ").trim()
}
