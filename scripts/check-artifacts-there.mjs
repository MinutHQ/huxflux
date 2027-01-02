/** The other way around: a hub shows an artifact whose home is a server made with the TypeScript library. An app asks
 * what the page of the artifact asks, and writes comments. */
import { deepEqual, equal, ok } from "node:assert/strict"

import { createClient, discover } from "../packages/common-artifacts/src/client/index.ts"
import { createHandler } from "../packages/common-artifacts/src/server/index.ts"
import { listen } from "../packages/common-artifacts/src/server/http/node.fixture.ts"
import { memoryHost } from "../packages/common-artifacts/src/testing/index.ts"
import { startHub } from "./artifacts-hub.mjs"

const scopes = ["read", "use", "comment", "write"]
const person = (id, name) => ({ person: { id, name }, system: { id: "other", name: "Other" }, scopes })
const host = memoryHost({
  api: "/v1",
  spaces: [{ id: "team", name: "Team", fileScope: "team", members: ["ada", "kim"] }],
  tokens: { ada: person("ada", "Ada"), kim: person("kim", "Kim") },
})

/** Kim's page, which Ada can use. */
async function share(address) {
  const kim = createClient({ home: await discover(address, { fetch }), token: "kim", actingAs: "person", fetch })
  const { artifact } = await kim.publish({
    space: "team", title: "Plan", text: "Plan", files: [{ path: "index.html", content: "<p>" }],
    data: { tasks: { change: "all" }, answers: { see: "own" }, votes: { onePerPerson: true }, news: { add: "write" } },
  })
  host.store.share(artifact.id, "ada", ["read", "use", "comment"])
  return { kim, artifact }
}

async function checkData(ask, kim, artifactId) {
  const result = async (asked) => {
    const { result: found, error } = await ask(asked)
    ok(found !== undefined, JSON.stringify(error))
    return found
  }
  const code = async (asked) => (await ask(asked)).error?.code
  const tasks = { collection: "tasks" }
  const { me, can } = await result({ do: "start" })
  deepEqual([me.name, can.includes("use"), can.includes("write")], ["Ada", true, false])

  const { after } = await result({ do: "list", ...tasks })
  const add = { do: "add", ...tasks, key: "1", value: { text: "\u{1f33b}" } }
  const mine = await result(add)
  deepEqual([mine.by.person.id, mine.value], [me.id, add.value])
  equal((await result(add)).id, mine.id)
  equal(await code({ ...add, value: 2 }), "invalid")
  equal(await code({ ...add, key: "2", value: "a".repeat(70_000) }), "too_large")

  const first = await result({ do: "changes", ...tasks, after, wait: 20 })
  equal(first.changed[0].id, mine.id)
  const waiting = result({ do: "changes", ...tasks, after: first.after, wait: 20 })
  await kim.data.add({ artifactId, ...tasks }, { value: "Kim's" })
  const [theirs] = (await waiting).changed
  equal(theirs.value, "Kim's")
  const change = { do: "change", ...tasks, id: theirs.id, rev: 1, value: null }
  deepEqual([(await result(change)).rev, await code(change)], [2, "conflict"])
  equal(await code({ do: "remove", ...tasks, id: theirs.id }), "not_allowed")
  deepEqual(await result({ do: "remove", ...tasks, id: mine.id }), {})

  await kim.data.add({ artifactId, collection: "answers" }, { value: "secret" })
  deepEqual((await result({ do: "list", collection: "answers" })).items, [])
  await result({ do: "add", collection: "votes", key: "1", value: 1 })
  equal(await code({ do: "add", collection: "votes", key: "2", value: 1 }), "conflict")
  equal(await code({ do: "add", collection: "news", key: "1", value: 1 }), "not_allowed")
  equal(await code({ do: "list", collection: "others" }), "not_found")
}

async function checkComments(request, comments, kim, { id, current }) {
  const place = { type: "quote", text: "p" }
  const { content: mine } = await request("POST", comments, { version: current, text: "\u{1f33b}", place })
  deepEqual([mine.by.person.name, mine.place], ["Ada", place])
  for (let index = 0; index < 110; index++) await kim.comments.add(id, { version: current, text: `${index}` })
  const all = []
  for (let cursor; ; ) {
    const { content } = await request("GET", comments + (cursor ? `?cursor=${encodeURIComponent(cursor)}` : ""))
    all.push(...content.items)
    cursor = content.next
    if (!cursor) break
  }
  equal(new Set(all.map((comment) => comment.id)).size, 111)
  const { content: edited } = await request("PATCH", `${comments}/${mine.id}`, { text: "New", resolved: true })
  ok(edited.resolved && edited.editedAt && edited.text === "New")
  equal((await request("PATCH", `${comments}/${all.at(-1).id}`, { text: "New" })).status, 403)
  equal((await request("DELETE", `${comments}/${mine.id}`)).status, 204)
  equal((await request("PATCH", `${comments}/${mine.id}`, { resolved: true })).status, 404)
}

const { server, address } = await listen(createHandler(host))
const { request, end } = await startHub()
try {
  const { kim, artifact } = await share(address)
  const connected = await request("POST", "/v1/artifact-servers", {
    url: address.replace("127.0.0.1", "localhost"), token: "ada",
  })
  const opened = await request("POST", `/v1/artifact-servers/${connected.content.id}/artifacts`, { id: artifact.id })
  ok(opened.content.id, JSON.stringify(opened))
  const here = `/v1/artifacts/${opened.content.id}`
  await checkData(async (asked) => (await request("POST", `${here}/data`, asked)).content, kim, artifact.id)
  await checkComments(request, `${here}/home/comments`, kim, artifact)
  console.info("A page and its comments work with a home made with the TypeScript library.")
} finally {
  await end()
  server.close()
  server.closeAllConnections()
}
