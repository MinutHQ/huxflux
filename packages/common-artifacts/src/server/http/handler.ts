import { ArtifactError } from "../../errors.ts"
import { createArtifacts, type Artifacts } from "../artifacts.ts"
import type { HttpHost } from "../host.ts"
import type { Action } from "../people.ts"
import { json, problem } from "./answers.ts"
import { askingFor, challenge, type Asking } from "./caller.ts"
import { Others } from "./others.ts"
import { recordLimits } from "../../limits.ts"
import type { Route } from "./route.ts"
import { hasComments, hasData, matching, routesOf } from "./routes.ts"

const WELL_KNOWN = "/.well-known/common-artifacts"

function description(host: HttpHost) {
  const { name, api, offers, auth, limits } = host
  const { fileBytes, versionBytes, files, manifestBytes } = limits
  return {
    versions: [1],
    name,
    api,
    features: [...(offers.push ? ["push"] : []), ...(hasComments(host) ? ["comments"] : []), ...(hasData(host) ? ["data"] : []), ...(offers.public ? ["public"] : [])],
    auth: [...(auth.oauth ? ["oauth"] : []), ...(auth.token ? ["token"] : [])],
    limits: { fileBytes, versionBytes, files, manifestBytes, ...(hasData(host) && recordLimits(limits)) },
  }
}

const notSignedIn = () => new ArtifactError("not_signed_in", "Sign in, or send a token that is still valid.")

class Handler<Context> {
  readonly #host: HttpHost<Context>
  readonly #artifacts: Artifacts<Context>
  readonly #others: Others
  readonly #routes: Route<Context>[]
  readonly #base: string

  constructor(host: HttpHost<Context>) {
    this.#host = host
    this.#artifacts = createArtifacts(host)
    this.#others = new Others(host.idSecret)
    this.#routes = routesOf(host)
    this.#base = `${new URL(host.api, "https://home.invalid").pathname.replace(/\/+$/, "")}/`
  }

  async answer(request: Request): Promise<Response> {
    const { pathname, searchParams } = new URL(request.url)
    const isRead = request.method === "GET" || request.method === "HEAD"
    if (pathname === WELL_KNOWN && isRead) return json(description(this.#host))
    const isInside = pathname.startsWith(this.#base)
    const match = isInside ? matching(this.#routes, request.method, pathname.slice(this.#base.length)) : null
    const artifactId = match?.route.path.startsWith("artifacts/*") ? match.ids[0] : undefined
    let missingScope: Action | undefined
    try {
      if (!isInside) throw new ArtifactError("not_found", "There is nothing at this address.")
      const asking = await askingFor(request, this.#host)
      if (asking && match && !asking.scopes.includes(match.route.scope)) missingScope = match.route.scope
      return await this.#run(request, searchParams, asking, match)
    } catch (error) {
      return this.#refused(request, error, artifactId, missingScope)
    }
  }

  async #run(
    request: Request,
    query: URLSearchParams,
    asking: Asking<Context> | null,
    match: ReturnType<typeof matching<Context>>,
  ): Promise<Response> {
    const { viewer, scopes } = asking ?? { viewer: null, scopes: [] }
    const exchange = { request, query, host: this.#host, artifacts: this.#artifacts, others: this.#others, scopes }
    if (viewer) {
      if (!match) throw new ArtifactError("not_found", "There is nothing at this address.")
      const { route, ids } = match
      if (!scopes.includes(route.scope)) {
        throw new ArtifactError("not_allowed", `This token doesn't allow "artifacts:${route.scope}".`)
      }
      return route.run({ ...exchange, caller: viewer }, ...ids)
    }
    const isAnyone = this.#host.offers.public && !request.headers.has("authorization")
    if (!isAnyone || !match?.route.isPublic) throw notSignedIn()
    try {
      return await match.route.run({ ...exchange, caller: null }, ...match.ids)
    } catch (error) {
      // Otherwise, anyone could find out which artifacts exist.
      const isHidden = error instanceof ArtifactError && ["not_found", "not_allowed", "gone"].includes(error.code)
      throw isHidden ? notSignedIn() : error
    }
  }

  #refused(request: Request, error: unknown, artifactId: string | undefined, scope: Action | undefined): Response {
    const isRefusal = error instanceof ArtifactError
    if (!isRefusal) this.#tell(error, request)
    const known = isRefusal ? error : new ArtifactError("internal", "Something went wrong here. Try again later.")
    const answer = problem(known, this.#others, artifactId)
    if (known.code === "not_signed_in" || scope) {
      answer.headers.set("www-authenticate", challenge(this.#host, request.headers.has("authorization"), scope))
    }
    return answer
  }

  #tell(error: unknown, request: Request): void {
    try {
      this.#host.onError?.(error, request)
    } catch {
      // The client gets its answer in any case.
    }
  }
}

/**
 * Answers all requests of other systems: `/.well-known/common-artifacts`, and everything below the address of the API.
 * It never throws.
 */
export function createHandler<Context = unknown>(host: HttpHost<Context>): (request: Request) => Promise<Response> {
  const handler = new Handler(host)
  return async (request) => {
    const answer = await handler.answer(request)
    if (request.method !== "HEAD" || answer.body === null) return answer
    await answer.body.cancel()
    return new Response(null, { status: answer.status, headers: answer.headers })
  }
}
