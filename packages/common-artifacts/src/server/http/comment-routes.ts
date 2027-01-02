import { ArtifactError } from "../../errors.ts"
import type { Place } from "../comment-store.ts"
import { empty, json } from "./answers.ts"
import { fieldsOf, textField } from "./body.ts"
import { keyOf, listed, pageOf, type Route } from "./route.ts"

/** Enough for the longest comment, however it's written. */
const MOST_OF_COMMENT = 100_000

export function commenting<Context>(): Route<Context>[] {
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
