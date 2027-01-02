import { ArtifactError } from "../../errors.ts"
import type { Artifacts } from "../artifacts.ts"
import type { HttpHost } from "../host.ts"
import type { Action, Caller, Viewer } from "../people.ts"
import type { Page } from "../store.ts"
import { json } from "./answers.ts"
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

type Run<Context, Who> = (exchange: Exchange<Context, Who>, ...ids: [string, string, string]) => Promise<Response>

interface Shape {
  method: "GET" | "POST" | "PUT" | "PATCH" | "DELETE"
  /** `*` is an ID. */
  path: string
  scope: Action
}

export type Route<Context> = Shape &
  ({ isPublic: true; run: Run<Context, Viewer<Context>> } | { isPublic: false; run: Run<Context, Caller<Context>> })

export const keyOf = (request: Request): string => {
  const key = request.headers.get("idempotency-key")
  if (key === null) throw new ArtifactError("invalid", "Idempotency-Key: is missing")
  return key
}

export const listed = <From, To>({ items, next }: Page<From>, toOther: (item: From) => To, more: object = {}) =>
  json({ items: items.map(toOther), ...(next !== undefined && { next }), ...more })

export const pageOf = (query: URLSearchParams) => {
  const cursor = query.get("cursor")
  return cursor === null ? {} : { cursor }
}
