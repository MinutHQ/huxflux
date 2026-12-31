import { ArtifactError } from "../../errors.ts"
import type { Artifacts } from "../artifacts.ts"
import type { Destination } from "../../publication.ts"
import type { Place } from "../comment-store.ts"
import type { HttpHost } from "../host.ts"
import type { Action, Caller, Viewer } from "../people.ts"
import type { Page } from "../store.ts"
import { empty, fileAnswer, json, manifestAnswer, taggedJson } from "./answers.ts"
import { fieldsOf, listField, sizeOf, textField } from "./body.ts"
import type { Others } from "./others.ts"

export interface Exchange<Context, Who> {
  request: Request
  query: URLSearchParams
  host: HttpHost<Context>
  artifacts: Artifacts<Context>
  others: Others
  caller: Who
  scopes: Action[]
}

type Run<Context, Who> = (exchange: Exchange<Context, Who>, ...ids: [string, string]) => Promise<Response>

interface Shape {
  method: "GET" | "POST" | "PUT" | "PATCH" | "DELETE"
  /** `*` is an ID. */
  path: string
  scope: Action
}

export type Route<Context> = Shape &
  ({ isPublic: true; run: Run<Context, Viewer<Context>> } | { isPublic: false; run: Run<Context, Caller<Context>> })

const keyOf = (request: Request): string => {
  const key = request.headers.get("idempotency-key")
  if (key === null) throw new ArtifactError("invalid", "Idempotency-Key: is missing")
  return key
}

const listed = <From, To>({ items, next }: Page<From>, toOther: (item: From) => To) =>
  json({ items: items.map(toOther), ...(next !== undefined && { next }) })

const pageOf = (query: URLSearchParams) => {
  const cursor = query.get("cursor")
  return cursor === null ? {} : { cursor }
}

/** JSON can write one letter with up to six. */
const mostOfManifest = (host: HttpHost) => host.limits.manifestBytes * 6 + 10_000

function reading<Context>(): Route<Context>[] {
  return [
    {
      method: "GET", path: "me", scope: "read", isPublic: false,
      // It belongs to no artifact, so it's another ID than in any of them.
      run: async ({ others, caller }) => json(others.person("", caller.person)),
    },
    {
      method: "GET", path: "spaces", scope: "read", isPublic: false,
      run: async ({ artifacts, others, caller, query }) =>
        listed(await artifacts.listSpaces(caller, pageOf(query)), (space) => others.space(space)),
    },
    {
      method: "GET", path: "artifacts", scope: "read", isPublic: false,
      run: async ({ artifacts, others, caller, query, scopes }) => {
        const space = query.get("space")
        const page = await artifacts.list(caller, { ...pageOf(query), ...(space !== null && { space }) })
        return listed(page, (artifact) => others.artifact(artifact, caller, scopes))
      },
    },
    {
      method: "GET", path: "artifacts/*", scope: "read", isPublic: true,
      run: async ({ artifacts, others, caller, request, scopes }, id) =>
        taggedJson(request, others.artifact(await artifacts.get(caller, id), caller, scopes)),
    },
    {
      method: "GET", path: "artifacts/*/versions", scope: "read", isPublic: true,
      run: async ({ artifacts, others, caller, query }, id) =>
        listed(await artifacts.listVersions(caller, id, pageOf(query)), (version) => others.version(id, version)),
    },
    {
      method: "GET", path: "artifacts/*/versions/*", scope: "read", isPublic: true,
      run: async ({ artifacts, caller, request }, id, version) =>
        manifestAnswer(request, version, (await artifacts.readVersion(caller, id, version)).bytes),
    },
    {
      method: "GET", path: "artifacts/*/files/*", scope: "read", isPublic: true,
      run: async ({ artifacts, caller, request }, id, sha256) =>
        fileAnswer(request, await artifacts.openFile(caller, id, sha256)),
    },
  ]
}

function sendingTo<Context>(place: "spaces" | "artifacts", to: (id: string) => Destination): Route<Context>[] {
  return [
    {
      method: "POST", path: `${place}/*/missing`, scope: "write", isPublic: false,
      run: async ({ artifacts, caller, host, request }, id) => {
        const fields = await fieldsOf(request, host.limits.files * 100 + 10_000)
        return json({ sha256: await artifacts.missing(caller, to(id), listField(fields, "sha256")) })
      },
    },
    {
      method: "PUT", path: `${place}/*/files/*`, scope: "write", isPublic: false,
      run: async ({ artifacts, caller, request }, id, sha256) => {
        const size = sizeOf(request)
        const content = request.body ?? new Blob([]).stream()
        await artifacts.upload(caller, to(id), { sha256, ...(size !== undefined && { size }) }, content)
        return empty()
      },
    },
  ]
}

function pushing<Context>(): Route<Context>[] {
  return [
    ...sendingTo<Context>("spaces", (space) => ({ space })),
    ...sendingTo<Context>("artifacts", (artifact) => ({ artifact })),
    {
      method: "POST", path: "artifacts", scope: "write", isPublic: false,
      run: async ({ artifacts, others, caller, host, request, scopes }) => {
        const key = keyOf(request)
        const fields = await fieldsOf(request, mostOfManifest(host))
        const input = { space: textField(fields, "space"), manifest: textField(fields, "manifest"), key }
        const { result, artifact } = await artifacts.create(caller, input)
        return json(others.artifact(artifact, caller, scopes), result === "created" ? 201 : 200)
      },
    },
    {
      method: "POST", path: "artifacts/*/versions", scope: "write", isPublic: false,
      run: async ({ artifacts, others, caller, host, request, scopes }, id) => {
        const fields = await fieldsOf(request, mostOfManifest(host))
        const basedOn = fields.basedOn == null ? null : textField(fields, "basedOn")
        const input = { artifact: id, basedOn, manifest: textField(fields, "manifest") }
        const { result, artifact } = await artifacts.addVersion(caller, input)
        return json(others.artifact(artifact, caller, scopes), result === "added" ? 201 : 200)
      },
    },
    {
      method: "DELETE", path: "artifacts/*/versions/*", scope: "write", isPublic: false,
      run: async ({ artifacts, caller }, id, version) => {
        await artifacts.deleteVersion(caller, id, version)
        return empty()
      },
    },
    {
      method: "DELETE", path: "artifacts/*", scope: "write", isPublic: false,
      run: async ({ artifacts, caller }, id) => {
        await artifacts.deleteArtifact(caller, id)
        return empty()
      },
    },
  ]
}

/** Enough for the longest comment, however it's written. */
const MOST_OF_COMMENT = 100_000

function commenting<Context>(): Route<Context>[] {
  return [
    {
      method: "GET", path: "artifacts/*/comments", scope: "read", isPublic: false,
      run: async ({ artifacts, others, caller, query }, id) =>
        listed(await artifacts.listComments(caller, id, pageOf(query)), (comment) => others.comment(id, comment)),
    },
    {
      method: "POST", path: "artifacts/*/comments", scope: "comment", isPublic: false,
      run: async ({ artifacts, others, caller, request }, id) => {
        const key = keyOf(request)
        const fields = await fieldsOf(request, MOST_OF_COMMENT)
        // Everything in it is checked before it's saved.
        const place = fields.place as Place | null | undefined
        const input = { version: textField(fields, "version"), text: textField(fields, "text"), ...(place != null && { place }), key }
        const { result, comment } = await artifacts.addComment(caller, id, input)
        return json(others.comment(id, comment), result === "created" ? 201 : 200)
      },
    },
    {
      method: "PATCH", path: "artifacts/*/comments/*", scope: "comment", isPublic: false,
      run: async ({ artifacts, others, caller, request }, id, commentId) => {
        const fields = await fieldsOf(request, MOST_OF_COMMENT)
        const { resolved } = fields
        if (resolved !== undefined && typeof resolved !== "boolean") {
          throw new ArtifactError("invalid", "resolved: must be true or false")
        }
        const change = {
          ...(fields.text !== undefined && { text: textField(fields, "text") }),
          ...(resolved !== undefined && { resolved }),
        }
        return json(others.comment(id, await artifacts.changeComment(caller, id, commentId, change)))
      },
    },
    {
      method: "DELETE", path: "artifacts/*/comments/*", scope: "comment", isPublic: false,
      run: async ({ artifacts, caller }, id, commentId) => {
        await artifacts.deleteComment(caller, id, commentId)
        return empty()
      },
    },
  ]
}

export const hasComments = ({ comments, offers }: HttpHost): boolean => comments !== undefined && offers.comments === true

export const routesOf = <Context>(host: HttpHost<Context>): Route<Context>[] => [
  ...reading<Context>(),
  ...(host.offers.push ? pushing<Context>() : []),
  ...(host.comments && host.offers.comments ? commenting<Context>() : []),
]

/** Finds the route and its IDs. `path` is what comes behind the address of the API. */
export function matching<Context>(routes: Route<Context>[], method: string, path: string) {
  const parts = path.split("/")
  for (const route of routes) {
    const wanted = route.path.split("/")
    if (route.method !== (method === "HEAD" ? "GET" : method) || wanted.length !== parts.length) continue
    if (!wanted.every((part, index) => part === "*" || part === parts[index])) continue
    try {
      const [first = "", second = ""] = parts.filter((_, index) => wanted[index] === "*").map(decodeURIComponent)
      return { route, ids: [first, second] as [string, string] }
    } catch {
      return null
    }
  }
  return null
}
