import { same } from "./host-kit.ts"
import { check, refused, type Answer, type By, type Row } from "./server-answers.ts"
import { fresh, pathOf, type Sending, type ServerKit } from "./server-kit.ts"
import type { Rules } from "./server-rules.ts"

/** A comment as in 4.9 of the specification. */
interface Comment {
  id: string
  version: string
  text: string
  place?: unknown
  by: By
  createdAt: string
  editedAt?: string
  resolved: boolean
}

const placeOf = ({ id }: Row) => `${pathOf(id)}/comments`

function send(kit: ServerKit, row: Row, comment: object, sending: Sending & { key?: string } = {}): Promise<Answer> {
  const { key = fresh(), ...rest } = sending
  const headers = { "idempotency-key": key, ...rest.headers }
  return kit.post(placeOf(row), { version: row.current, text: fresh(), ...comment }, { ...rest, headers })
}

async function add(kit: ServerKit, row: Row, text: string, sending?: Sending): Promise<Comment> {
  return (await send(kit, row, { text }, sending)).is(201, "a new comment").json<Comment>()
}

function patch(kit: ServerKit, row: Row, { id }: Comment, change: object, sending: Sending = {}): Promise<Answer> {
  const headers = { "content-type": "application/json" }
  return kit.send("PATCH", `${placeOf(row)}/${encodeURIComponent(id)}`, { ...sending, headers, body: JSON.stringify(change) })
}

const remove = (kit: ServerKit, row: Row, { id }: Comment, sending?: Sending) =>
  kit.delete(`${placeOf(row)}/${encodeURIComponent(id)}`, sending)

export const comments: Rules = {
  "a comment is listed, changed and deleted": {
    needs: ["push", "comments"],
    async run(kit) {
      const row = await kit.create()
      const text = "F\u00f6r alla\n\u{1f33b} <b>"
      const place = { type: "area", x: 0.25, y: 0.5, width: 0.5, height: 0.125 }
      const first = (await send(kit, row, { text, place })).is(201, "a new comment").json<Comment>()
      same([first.version, first.text, first.place], [row.current, text, place], "version, text and place")
      same([first.by.person?.id, first.resolved, first.editedAt], [row.me, false, undefined], "by, resolved and editedAt")
      const quote = { type: "quote", text: "F\u00f6r" }
      const second = (await send(kit, row, { place: quote })).is(201, "a comment on words").json<Comment>()
      same(second.place, quote, "the words")
      same(await kit.all<Comment>(placeOf(row)), [first, second], "the list, the oldest first")

      const resolved = (await patch(kit, row, first, { resolved: true })).is(200, "resolving it").json<Comment>()
      same(resolved, { ...first, resolved: true }, "a resolved comment")
      const edited = (await patch(kit, row, first, { text: "New" })).is(200, "a new text").json<Comment>()
      check(edited.editedAt !== undefined, "editedAt: is missing after a new text")
      same(edited, { ...resolved, text: "New", editedAt: edited.editedAt }, "a comment with a new text")
      ;(await remove(kit, row, first)).is(204, "deleting it")
      same(await kit.all<Comment>(placeOf(row)), [second], "the list afterwards")
      refused(await patch(kit, row, first, { resolved: false }), "not_found", "changing a deleted comment")
    },
  },

  "wrong comments are refused": {
    needs: ["push", "comments"],
    async run(kit) {
      const row = await kit.create()
      const area = { type: "area", x: 0.75, y: 0, width: 0.5, height: 0.5 }
      for (const wrong of [{ text: " " }, { text: 1 }, { place: area }, { place: { type: "page" } }]) {
        refused(await send(kit, row, wrong), "invalid", JSON.stringify(wrong))
      }
      refused(await send(kit, row, { version: "0".repeat(64) }), "not_found", "a comment on an unknown version")
      const without = await kit.post(placeOf(row), { version: row.current, text: "a" })
      refused(without, "invalid", "a comment without an Idempotency-Key")
      same(await kit.all(placeOf(row)), [], "the list")
    },
  },

  "a key adds one comment": {
    needs: ["push", "comments"],
    async run(kit) {
      const row = await kit.create()
      const [key, text] = [fresh(), fresh()]
      const first = (await send(kit, row, { text }, { key })).is(201, "a new comment").json<Comment>()
      const again = (await send(kit, row, { text }, { key })).is(200, "the same key again").json<Comment>()
      same(again, first, "the comment")
      refused(await send(kit, row, { text: "Other" }, { key }), "invalid", "another comment with the same key")
      const place = { type: "quote", text }
      refused(await send(kit, row, { text, place }, { key }), "invalid", "another place with the same key")
      same(await kit.all<Comment>(placeOf(row)), [first], "the list")
    },
  },

  "an agent can't change what its person wrote": {
    needs: ["push", "comments"],
    async run(kit) {
      const row = await kit.create()
      const mine = await add(kit, row, "Mine")
      const as = "agent" as const
      refused(await patch(kit, row, mine, { text: "Other" }, { as }), "not_allowed", "a new text by an agent")
      check(mine.by.agent === undefined, "a comment of a person has an agent")
      same(await kit.all<Comment>(placeOf(row), { as }), [mine], "the list for the agent")
      refused(await send(kit, row, {}, { as }), "not_allowed", "a comment by an agent that may only read and write")
    },
  },

  "comments of others can only be changed by whoever may": {
    needs: ["push", "comments", "someoneElse", "share"],
    async run(kit) {
      const row = await kit.create()
      const who = kit.someoneElse
      const mine = await add(kit, row, "Mine")
      refused(await kit.get(placeOf(row), { who }), "not_found", "reading comments of a hidden artifact")
      refused(await send(kit, row, {}, { who }), "not_found", "commenting on a hidden artifact")
      await kit.share(row, ["read"])
      same((await kit.all<Comment>(placeOf(row), { who })).length, 1, "comments for someone who may read")
      refused(await send(kit, row, {}, { who }), "not_allowed", "commenting with read alone")

      await kit.share(row, ["read", "comment"], ["read", "comment"])
      const key = fresh()
      const theirs = (await send(kit, row, { text: "Theirs" }, { who, key })).is(201, "with comment").json<Comment>()
      const own = (await send(kit, row, { text: "Own" }, { key })).is(201, "the same key of someone else").json<Comment>()
      check(own.id !== theirs.id, "two people got the same comment for the same key")
      check(theirs.by.person?.id !== mine.by.person?.id, "two people have the same ID")
      refused(await patch(kit, row, mine, { text: "Other" }, { who }), "not_allowed", "a new text for someone else's")
      refused(await patch(kit, row, mine, { resolved: true }, { who }), "not_allowed", "resolving someone else's")
      refused(await remove(kit, row, mine, { who }), "not_allowed", "deleting someone else's")
      const byAgent = await add(kit, row, "Agent's", { who, as: "agent" })
      check(byAgent.by.agent !== undefined && byAgent.by.person !== undefined, "a comment by an agent must name both")

      refused(await patch(kit, row, theirs, { text: "Other" }), "not_allowed", "a new text by whoever may write")
      ;(await patch(kit, row, theirs, { resolved: true })).is(200, "resolving by whoever may write")
      ;(await remove(kit, row, theirs)).is(204, "deleting by whoever may write")
    },
  },

  "without signing in, there are no comments": {
    needs: ["push", "comments"],
    async run(kit) {
      const row = await kit.create()
      await kit.server.makePublic?.(row.id)
      refused(await kit.get(placeOf(row), { who: null }), "not_signed_in", "reading comments")
      refused(await send(kit, row, {}, { who: null }), "not_signed_in", "commenting")
    },
  },
}
