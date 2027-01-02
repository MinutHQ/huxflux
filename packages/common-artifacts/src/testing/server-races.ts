import { same, times } from "./host-kit.ts"
import { check, type Answer, type Row } from "./server-answers.ts"
import { fileOf, fresh, hashOf, manifestOf, pathOf } from "./server-kit.ts"
import type { Rules } from "./server-rules.ts"

const MANY = 20
const ROUNDS = 3

const statuses = (answers: Answer[]): Record<string, number> => {
  const counts: Record<string, number> = {}
  for (const { status } of answers) counts[status] = (counts[status] ?? 0) + 1
  return counts
}

async function rounds(run: () => Promise<void>): Promise<void> {
  for (let round = 0; round < ROUNDS; round++) await run()
}

export const races: Rules = {
  "20 editors at once: only one wins": {
    needs: ["push"],
    run: (kit) => rounds(async () => {
      const file = await kit.upload("a.txt", fresh())
      const row = await kit.create()
      const answers = await times(MANY, () => kit.add(row, row.current, manifestOf(fresh(), [file])))
      same(statuses(answers), { 201: 1, 409: MANY - 1 }, "how often each status came")
      const winner = answers.find(({ status }) => status === 201)?.json<Row>().current
      same((await kit.artifact(row.id)).current, winner, "the current version")
      same((await kit.all(`${pathOf(row.id)}/versions`)).length, 2, "entries in the history")
    }),
  },

  "20 requests with one key at once: one artifact": {
    needs: ["push"],
    run: (kit) => rounds(async () => {
      const [key, manifest] = [fresh(), manifestOf(fresh(), [await kit.upload("a.txt", fresh())])]
      const answers = await times(MANY, () => kit.tryCreate(manifest, key))
      same(statuses(answers), { 200: MANY - 1, 201: 1 }, "how often each status came")
      same(new Set(answers.map((answer) => answer.json<Row>().id)).size, 1, "artifacts")
    }),
  },

  "20 uploads of one file at once: all succeed, and it can be used": {
    needs: ["push"],
    run: (kit) => rounds(async () => {
      const content = fresh()
      same(statuses(await times(MANY, () => kit.put(kit.spaceOf(), content))), { 204: MANY }, "how often each status came")
      await kit.create(content)
    }),
  },

  "publishing a file again while its version is deleted: nothing is lost": {
    needs: ["push"],
    run: (kit) => rounds(async () => {
      await times(MANY, async () => {
        const content = fresh()
        const old = await kit.create(content)
        await kit.next(old)
        // Not sent again, so only the version that gets deleted keeps it.
        const file = fileOf("a.txt", content)
        const [deleted, made] = await Promise.all([
          kit.delete(`${pathOf(old.id)}/versions/${old.current}`),
          kit.tryCreate(manifestOf(fresh(), [file])),
        ])
        deleted.is(204, "deleting the old version")
        check([201, 409].includes(made.status), `publishing the file again: got status ${made.status}`)
        if (made.status !== 201) return
        const answer = await kit.file(`${pathOf(made.json<Row>().id)}/files/${hashOf(content)}`)
        same(answer.is(200, "the file of the new artifact").text, content, "the content")
      })
    }),
  },
}
