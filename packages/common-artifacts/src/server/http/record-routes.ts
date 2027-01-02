import { ArtifactError } from "../../errors.ts"
import { recordLimits } from "../../limits.ts"
import type { HttpHost } from "../host.ts"
import { empty, json } from "./answers.ts"
import { fieldsOf } from "./body.ts"
import { keyOf, listed, pageOf, type Route } from "./route.ts"

function secondsOf(query: URLSearchParams): number {
  const wait = query.get("wait") ?? "0"
  if (/^\d{1,6}$/.test(wait)) return Number(wait)
  throw new ArtifactError("invalid", "wait: must be a number of seconds")
}

function revOf(request: Request): number {
  const [, rev] = /^(?:W\/)?"?(\d{1,15})"?$/.exec(request.headers.get("if-match") ?? "") ?? []
  if (rev !== undefined) return Number(rev)
  throw new ArtifactError("invalid", "If-Match: must have the `rev` of the record that you have")
}

async function valueOf(request: Request, most: number): Promise<unknown> {
  const fields = await fieldsOf(request, most)
  if (Object.hasOwn(fields, "value")) return fields.value
  throw new ArtifactError("invalid", "value: is missing")
}

function reading<Context>(): Route<Context>[] {
  return [
    {
      method: "GET", path: "artifacts/*/data/*", scope: "read", isPublic: false,
      run: async ({ artifacts, others, caller, query }, artifactId, collection) => {
        const { after, ...page } = await artifacts.listRecords(caller, { artifactId, collection }, pageOf(query))
        return listed(page, (record) => others.record(artifactId, record), { after })
      },
    },
    {
      method: "GET", path: "artifacts/*/data/*/changes", scope: "read", isPublic: false,
      run: async ({ artifacts, others, caller, query, request }, artifactId, collection) => {
        const after = query.get("after")
        if (after === null) throw new ArtifactError("invalid", "after: is missing")
        const since = { after, waitSeconds: secondsOf(query), signal: request.signal }
        const { changed, ...rest } = await artifacts.recordChanges(caller, { artifactId, collection }, since)
        return json({ changed: changed.map((record) => others.record(artifactId, record)), ...rest })
      },
    },
  ]
}

export function saving<Context>({ limits }: HttpHost<Context>): Route<Context>[] {
  // JSON can write one letter with up to six.
  const most = recordLimits(limits).recordBytes * 6 + 10_000
  return [
    ...reading<Context>(),
    {
      method: "POST", path: "artifacts/*/data/*", scope: "use", isPublic: false,
      run: async ({ artifacts, others, caller, request }, artifactId, collection) => {
        const input = { key: keyOf(request), value: await valueOf(request, most) }
        const { result, record } = await artifacts.addRecord(caller, { artifactId, collection }, input)
        return json(others.record(artifactId, record), result === "created" ? 201 : 200)
      },
    },
    {
      method: "PUT", path: "artifacts/*/data/*/*", scope: "use", isPublic: false,
      run: async ({ artifacts, others, caller, request }, artifactId, collection, id) => {
        const change = { id, rev: revOf(request), value: await valueOf(request, most) }
        return json(others.record(artifactId, await artifacts.changeRecord(caller, { artifactId, collection }, change)))
      },
    },
    {
      method: "DELETE", path: "artifacts/*/data/*/*", scope: "use", isPublic: false,
      run: async ({ artifacts, caller }, artifactId, collection, id) => {
        await artifacts.removeRecord(caller, { artifactId, collection }, id)
        return empty()
      },
    },
  ]
}
