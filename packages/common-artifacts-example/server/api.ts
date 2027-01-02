import { answerEditing } from "@common-artifacts/editing"
import { ArtifactError, type Caller } from "@common-artifacts/sdk/server"

import { PEOPLE, type Home } from "./home.ts"
import { NEW } from "./samples.ts"

/** Between two steps of the agent. */
const STEP_MS = 1400
const STATUS: Record<string, number> = { invalid: 400, not_signed_in: 401, not_allowed: 403, not_found: 404, gone: 410, conflict: 409 }

const nothing = () => new Response(null, { status: 204 })
const notFound = () => new ArtifactError("not_found", "There is no such address.")

/** Everybody may be anybody here. A real system signs people in. */
function callerOf(request: Request): Caller {
  const person = PEOPLE.find((one) => one.id === request.headers.get("x-person"))
  if (!person) throw new ArtifactError("not_signed_in", "Say who you are with `x-person`.")
  return { actingAs: "person", person }
}

/** Answers what comes behind `/api/`. */
export async function answer(home: Home, request: Request): Promise<Response> {
  const parts = new URL(request.url).pathname.split("/").slice(2).map(decodeURIComponent)
  try {
    if (parts[0] === "people") return Response.json(PEOPLE)
    if (parts[0] !== "artifacts") throw notFound()
    return await artifacts(home, request, callerOf(request), parts.slice(1))
  } catch (error) {
    const isKnown = error instanceof ArtifactError
    if (!isKnown) console.error(error)
    const { code, message } = isKnown ? error : { code: "internal", message: "Something went wrong here." }
    return Response.json({ error: { code, message } }, { status: STATUS[code] ?? 500 })
  }
}

async function artifacts(home: Home, request: Request, caller: Caller, [id, what, which = "", then]: string[]): Promise<Response> {
  const isPost = request.method === "POST"
  if (id === undefined) {
    if (!isPost) return Response.json(await home.list(caller))
    const { kind } = (await request.json()) as { kind: string }
    const sample = Object.hasOwn(NEW, kind) ? NEW[kind] : undefined
    if (!sample) throw new ArtifactError("invalid", "kind: must be markdown or html")
    return Response.json(await home.create(caller, sample), { status: 201 })
  }
  if (what === "editing") {
    const device = request.headers.get("x-device") ?? "Web"
    return answerEditing(home.editing, { request, caller, artifact: id, rest: which, device }, console.error)
  }
  if (isPost && what === "agent") return home.askAgent(caller, id, STEP_MS).then(nothing)
  if (isPost && what === "versions" && then === "restore") return home.restore(caller, id, which).then(nothing)
  if (isPost) throw notFound()
  if (what === undefined) return Response.json(await home.get(caller, id))
  if (what === "versions" && !which) return Response.json(await home.versions(caller, id))
  if (what === "versions") return Response.json((await home.artifacts.readVersion(caller, id, which)).manifest)
  if (what !== "files") throw notFound()
  const content = await (await home.artifacts.openFile(caller, id, which)).read()
  // Never as a page of this address: whatever is in it could do what the user can do here.
  return new Response(content, { headers: { "content-type": "application/octet-stream", "x-content-type-options": "nosniff" } })
}
