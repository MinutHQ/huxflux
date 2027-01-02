import type { AddCommentResult, CommentRow, CommentStore } from "../server/comment-store.ts"
import type { Caller } from "../server/people.ts"
import { authorOf } from "../server/rights.ts"
import { after, count, same, START, times, type Kit } from "./host-kit.ts"

type Rule = <Context>(kit: Kit<Context>) => Promise<void>

function commentsOf<Context>({ host }: Kit<Context>): CommentStore<Context> {
  if (host.comments) return host.comments
  throw new Error("`open` must return `comments` too")
}

interface Writing<Context> {
  who?: Caller<Context>
  key?: string
}

function add<Context>(kit: Kit<Context>, artifactId: string, text: string, { who = kit.ada, key = kit.key() }: Writing<Context> = {}) {
  const place = { type: "area" as const, x: 0.25, y: 0, width: 0.5, height: 0.1 }
  const comment = { version: kit.id("v1"), text, place, by: authorOf(who), createdAt: START, resolved: false }
  return commentsOf(kit).addComment(who, { artifactId, comment, idempotency: { key, request: kit.id(text) } })
}

function commentIn(added: AddCommentResult): CommentRow {
  if ("comment" in added) return added.comment
  throw new Error(`addComment: expected a comment, got ${added.result}`)
}

const textsOf = (rows: CommentRow[]) => rows.map(({ text }) => text)

export const comments: Record<string, Rule> = {
  "a comment comes back as it was saved": async (kit) => {
    const store = commentsOf(kit)
    const { id } = await kit.create("v1")
    const text = "Zwei\nZeilen \u{1f33b} ' OR 1=1"
    const row = commentIn(await add(kit, id, text, { who: kit.agentOf(kit.ada) }))
    same(row, {
      id: row.id, version: kit.id("v1"), text, place: { type: "area", x: 0.25, y: 0, width: 0.5, height: 0.1 },
      by: authorOf(kit.agentOf(kit.ada)), createdAt: START, resolved: false,
    }, "what addComment returns")
    same(await store.getComment(id, row.id), row, "getComment")
    same((await store.listComments(id, { limit: 9 })).items, [row], "listComments")
  },

  "a change of a comment leaves the rest as it is": async (kit) => {
    const store = commentsOf(kit)
    const { id } = await kit.create("v1")
    const [row, other] = [commentIn(await add(kit, id, "a")), commentIn(await add(kit, id, "b"))]
    const resolved = await store.changeComment(kit.ada, { artifactId: id, commentId: row.id, changes: { resolved: true } })
    same(resolved, { ...row, resolved: true }, "with only resolved")
    const changes = { text: "c", editedAt: after(1) }
    const edited = await store.changeComment(kit.ada, { artifactId: id, commentId: row.id, changes })
    same(edited, { ...row, resolved: true, ...changes }, "with only the text")
    same((await store.listComments(id, { limit: 9 })).items, [edited, other], "the list")
  },

  "a comment belongs to one artifact": async (kit) => {
    const store = commentsOf(kit)
    const [mine, other] = [await kit.create("v1"), await kit.create("v1")]
    const row = commentIn(await add(kit, mine.id, "a"))
    same(await store.getComment(other.id, row.id), null, "getComment with another artifact")
    const wrong = { artifactId: other.id, commentId: row.id }
    same(await store.changeComment(kit.ada, { ...wrong, changes: { resolved: true } }), null, "changeComment with another artifact")
    await store.deleteComment(kit.ada, wrong)
    same(await store.getComment(mine.id, row.id), row, "the comment afterwards")
    same((await store.listComments(other.id, { limit: 9 })).items, [], "the list of the other artifact")
    for (const id of ["", "' OR 1=1", "\u{1f4c8}", "9".repeat(500)]) {
      same(await store.getComment(mine.id, id), null, `the comment "${id}"`)
    }
  },

  "a list of comments has pages, the oldest first": async (kit) => {
    const { id } = await kit.create("v1")
    for (const text of ["a", "b", "c"]) await add(kit, id, text)
    const first = await commentsOf(kit).listComments(id, { limit: 2 })
    same(textsOf(first.items), ["a", "b"], "the first page")
    if (first.next === undefined) throw new Error("There must be a second page")
    const second = await commentsOf(kit).listComments(id, { limit: 2, cursor: first.next })
    same([textsOf(second.items), second.next], [["c"], undefined], "the second page")
  },

  "a key of a person adds one comment to an artifact": async (kit) => {
    const key = kit.key()
    const [one, other] = [await kit.create("v1"), await kit.create("v1")]
    const first = commentIn(await add(kit, one.id, "a", { key }))
    same(await add(kit, one.id, "a", { key }), { result: "repeated", comment: first }, "the same again")
    same((await add(kit, one.id, "b", { key })).result, "key_reused", "another comment with the same key")
    same((await add(kit, other.id, "a", { key })).result, "created", "in another artifact")
    await kit.host.share(one.id, kit.kim, ["read", "comment"])
    same((await add(kit, one.id, "a", { key, who: kit.kim })).result, "created", "of someone else")
    await commentsOf(kit).deleteComment(kit.ada, { artifactId: one.id, commentId: first.id })
    same((await add(kit, one.id, "b", { key })).result, "created", "once the comment is deleted")
  },

  "comments are deleted together with their artifact": async (kit) => {
    const store = commentsOf(kit)
    const { id } = await kit.create("v1")
    const row = commentIn(await add(kit, id, "a"))
    await kit.deleteArtifact(id)
    same(await store.getComment(id, row.id), null, "getComment")
    same((await store.listComments(id, { limit: 9 })).items, [], "listComments")
    same((await add(kit, id, "b")).result, "not_found", "addComment")
    await store.deleteComment(kit.ada, { artifactId: id, commentId: row.id })
  },
}

export const commentRaces: Record<string, Rule> = {
  "20 comments with one key at once: only one is kept": async (kit) => {
    const { id } = await kit.create("v1")
    const key = kit.key()
    const results = await times(20, () => add(kit, id, "a", { key }))
    same(count(results), { created: 1, repeated: 19 }, "what they hear")
    same((await commentsOf(kit).listComments(id, { limit: 100 })).items.length, 1, "comments")
  },
}
