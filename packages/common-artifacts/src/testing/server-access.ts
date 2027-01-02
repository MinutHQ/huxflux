import { same } from "./host-kit.ts"
import { check, refused, type Answer, type Problem, type Row, type Version } from "./server-answers.ts"
import { fresh, hashOf, manifestOf, pathOf, type Sending, type ServerKit } from "./server-kit.ts"
import type { Rules } from "./server-rules.ts"

const PEOPLE = ["push", "someoneElse"] as const

/** Everything that one can try with an artifact. */
async function attempts(kit: ServerKit, { id, current }: Row, content: string, sending: Sending): Promise<Record<string, Answer>> {
  const place = pathOf(id)
  const manifest = manifestOf(fresh(), [])
  return {
    reading: await kit.get(place, sending),
    "reading the history": await kit.get(`${place}/versions`, sending),
    "reading a version": await kit.get(`${place}/versions/${current}`, sending),
    "reading a file": await kit.get(`${place}/files/${hashOf(content)}`, sending),
    "asking for missing files": await kit.post(`${place}/missing`, { sha256: [hashOf(content)] }, sending),
    "sending a file": await kit.put(place, fresh(), sending),
    "adding a version": await kit.add({ id } as Row, current, manifest, sending),
    "deleting a version": await kit.delete(`${place}/versions/${current}`, sending),
    deleting: await kit.delete(place, sending),
  }
}
const CHANGES = ["asking for missing files", "sending a file", "adding a version", "deleting a version", "deleting"]

/** What the answer says, without the ID that was asked for. */
const words = (answer: Answer, id: string): Problem => {
  const problem = refused(answer, "not_found", "an artifact that can't be seen")
  return { ...problem, ...(problem.detail !== undefined && { detail: problem.detail.replaceAll(id, "") }) }
}

export const people: Rules = {
  "what someone can't see looks as if it doesn't exist": {
    needs: [...PEOPLE],
    async run(kit) {
      const content = fresh()
      const row = await kit.create(content)
      const nothing = { ...row, id: `${row.id.slice(0, -1)}${row.id.endsWith("0") ? "1" : "0"}` }
      const sending = { who: kit.someoneElse }
      const [hidden, absent] = [await attempts(kit, row, content, sending), await attempts(kit, nothing, content, sending)]
      for (const [what, answer] of Object.entries(hidden)) {
        const other = absent[what]
        if (other) same(words(answer, row.id), words(other, nothing.id), what)
      }
      const list = await kit.all<Row>("artifacts", sending)
      check(!list.some(({ id }) => id === row.id), "the list has an artifact of someone else")
      same((await kit.artifact(row.id)).current, row.current, "the artifact afterwards")
      ;(await kit.delete(pathOf(row.id))).is(204, "deleting it")
      for (const [what, answer] of Object.entries(await attempts(kit, row, content, sending))) {
        refused(answer, "not_found", `${what} after it was deleted`)
      }
    },
  },

  "nobody finds out which files others have": {
    needs: [...PEOPLE],
    async run(kit) {
      const { someoneElse } = kit
      const content = fresh()
      const file = await kit.upload("a.txt", content)
      await kit.create(content)
      const place = kit.spaceOf(someoneElse)
      same(await kit.missing(place, [file.sha256], { who: someoneElse }), [file.sha256], "a file of someone else")
      const problem = refused(await kit.tryCreate(manifestOf(fresh(), [file]), fresh(), { who: someoneElse }), "missing_files", "using it")
      same(problem.sha256, [file.sha256], "sha256")
    },
  },

  "a key belongs to one person": {
    needs: [...PEOPLE],
    async run(kit) {
      const key = fresh()
      const mine = (await kit.tryCreate(manifestOf(fresh(), [await kit.upload("a.txt", fresh())]), key)).is(201, "a new artifact")
      const who = kit.someoneElse
      const file = await kit.upload("a.txt", fresh(), { who })
      const theirs = (await kit.tryCreate(manifestOf(fresh(), [file]), key, { who })).is(201, "the same key of someone else")
      check(mine.json<Row>().id !== theirs.json<Row>().id, "two people got the same artifact for the same key")
    },
  },

  "whoever may only read can't change anything": {
    needs: [...PEOPLE, "share"],
    async run(kit) {
      const content = fresh()
      const row = await kit.create(content)
      await kit.share(row, ["read"])
      const { access } = await kit.artifact(row.id, { who: kit.someoneElse })
      same([access.can, access.visibleTo], [["read"], "shared"], "can and visibleTo")
      const answers = await attempts(kit, row, content, { who: kit.someoneElse })
      for (const [what, answer] of Object.entries(answers)) {
        if (CHANGES.includes(what)) refused(answer, "not_allowed", what)
        else check([200, 307].includes(answer.status), `${what}: got status ${answer.status}`)
      }
      await kit.share(row, [])
      refused(await kit.get(pathOf(row.id), { who: kit.someoneElse }), "not_found", "right after access was taken away")
    },
  },

  "an editor can send a new version without knowing the space": {
    needs: [...PEOPLE, "share"],
    async run(kit) {
      const row = await kit.create()
      await kit.share(row, ["read", "use", "comment", "write"])
      const who = kit.someoneElse
      const content = fresh()
      const place = pathOf(row.id)
      same(await kit.missing(place, [hashOf(content)], { who }), [hashOf(content)], "missing at first")
      ;(await kit.put(place, content, { who })).is(204, "sending a file for an artifact")
      same(await kit.missing(place, [hashOf(content)], { who }), [], "missing afterwards")
      const file = { path: "a", type: "text/plain", size: content.length, sha256: hashOf(content) }
      const next = (await kit.add(row, row.current, manifestOf(fresh(), [file]), { who })).is(201, "a new version").json<Row>()
      same(next.updatedBy?.person?.id, next.me, "who published it")
      check(next.me !== (await kit.artifact(row.id)).me, "two people have the same ID")
    },
  },

  "the ETag changes with the access": {
    needs: [...PEOPLE, "share"],
    async run(kit) {
      const row = await kit.create()
      const tagFor = async () =>
        (await kit.get(pathOf(row.id), { who: kit.someoneElse })).is(200, "a shared artifact").headers.get("etag")
      await kit.share(row, ["read"])
      const before = await tagFor()
      await kit.share(row, ["read", "comment"])
      check(before !== await tagFor(), "the ETag is the same, although the access isn't")
    },
  },
}

export const agents: Rules = {
  "agents can go on with what their system pushed for this person": {
    needs: ["push"],
    async run(kit) {
      for (const as of ["person", "agent"] as const) {
        const row = await kit.create(fresh(), { as })
        same((await kit.artifact(row.id)).access.agents, ["read", "write"], `access.agents of what the ${as} pushed`)
        const next = await kit.next(await kit.artifact(row.id, { as: "agent" }), fresh(), { as: "agent" })
        same((await kit.artifact(row.id)).current, next.current, "the version of the agent")
      }
    },
  },

  "agents don't hear which files their person has sent": {
    needs: ["push"],
    async run(kit) {
      const [content, own] = [fresh(), fresh()]
      const file = await kit.upload("a.txt", content)
      const agent = { as: "agent" } as const
      same(await kit.missing(kit.spaceOf(), [file.sha256], agent), [file.sha256], "a file that only the person sent")
      const problem = refused(await kit.tryCreate(manifestOf(fresh(), [file]), fresh(), agent), "missing_files", "using it")
      same(problem.sha256, [file.sha256], "sha256")
      await kit.upload("a.txt", own, agent)
      same(await kit.missing(kit.spaceOf(), [hashOf(own)], agent), [], "a file that an agent sent")
      await kit.create(content)
      same(await kit.missing(kit.spaceOf(), [file.sha256], agent), [], "a file of an artifact that agents may read")
    },
  },

  "agents start with nothing, and a request that doesn't say for whom it is counts as theirs": {
    needs: [...PEOPLE, "share"],
    async run(kit) {
      const content = fresh()
      const row = await kit.create(content)
      const who = kit.someoneElse
      await kit.share(row, ["read", "use", "comment", "write"], [])
      same((await kit.artifact(row.id, { who })).access.agents, [], "access.agents")
      for (const as of ["agent", null] as const) {
        const what = as ?? "no header"
        for (const [name, answer] of Object.entries(await attempts(kit, row, content, { who, as }))) {
          refused(answer, "not_found", `${name} for ${what}`)
        }
        check(!(await kit.all<Row>("artifacts", { who, as })).some(({ id }) => id === row.id), `the list for ${what} has it`)
      }
      await kit.share(row, ["read", "use", "comment", "write"], ["read"])
      same((await kit.artifact(row.id, { who, as: "agent" })).access.agents, ["read"], "access.agents")
      const answers = await attempts(kit, row, content, { who, as: "agent" })
      for (const what of CHANGES) if (answers[what]) refused(answers[what], "not_allowed", `${what} for an agent that may read`)
    },
  },

  "both the agent and its person are named": {
    needs: ["push"],
    async run(kit) {
      const name = "R\u00e9port agent \u62a5"
      const headers = { "common-artifacts-agent": encodeURIComponent(name) }
      const { id, me } = await kit.create(fresh(), { as: "agent", headers })
      const read = async (path: string, of: (value: never) => unknown) => of((await kit.get(path)).is(200, path).json())
      const by = await read(pathOf(id), (row: Row) => row.updatedBy) as Row["updatedBy"]
      same([by?.person?.id, by?.agent?.name], [me, name], "the person and the agent")
      check(Boolean(by?.agent?.system), "agent.system: must name the system that asks")
      same(await read(`${pathOf(id)}/versions`, (page: { items: Version[] }) => page.items[0]?.by), by, "by in the history")
      const { updatedBy } = await kit.create()
      check(updatedBy?.person !== undefined && updatedBy.agent === undefined, "what a person does has only the person")
    },
  },

  "nobody can be followed from one artifact to another": {
    needs: ["push"],
    async run(kit) {
      const rows = [await kit.create(), await kit.create()]
      const { id } = (await kit.get("me")).json<{ id: string }>()
      same(new Set([id, ...rows.map(({ me }) => me)]).size, 3, "different IDs of one person")
      for (const row of rows) {
        same([row.updatedBy?.person?.id, (await kit.artifact(row.id)).me], [row.me, row.me], "the ID in one artifact")
      }
    },
  },
}

export const anyone: Rules = {
  "without signing in, only what is public can be read": {
    needs: ["push", "public", "makePublic"],
    async run(kit) {
      const content = fresh()
      const [row, hidden] = [await kit.create(content), await kit.create(content)]
      await kit.server.makePublic?.(row.id)
      const sending = { who: null }
      const answers = await attempts(kit, row, content, sending)
      for (const [what, answer] of Object.entries(answers)) {
        if (CHANGES.includes(what)) refused(answer, "not_signed_in", what)
        else check([200, 307].includes(answer.status), `${what}: got status ${answer.status}`)
      }
      const shown = await kit.artifact(row.id, sending)
      same([shown.access.can, shown.access.visibleTo, "me" in shown], [["read"], "public", false], "can, visibleTo and me")
      for (const { id } of [hidden, { id: fresh() }]) {
        for (const [what, answer] of Object.entries(await attempts(kit, { ...hidden, id }, content, sending))) {
          refused(answer, "not_signed_in", what)
        }
      }
    },
  },

  "without signing in, nothing private can be read": {
    needs: ["push"],
    async run(kit) {
      const content = fresh()
      const answers = await attempts(kit, await kit.create(content), content, { who: null })
      for (const [what, answer] of Object.entries(answers)) refused(answer, "not_signed_in", what)
    },
  },
}
