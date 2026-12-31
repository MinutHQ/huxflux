import { expect, it } from "vitest"

import { hashContent } from "../format/index.ts"
import { memoryHost } from "../testing/index.ts"
import { createArtifacts, createHandler, type ArtifactStore, type Caller, type HttpHost } from "./index.ts"
import { ada, adaHerself, all, page, spaces } from "./server.fixture.ts"

interface Place {
  conversation: string
}

/** Fails as soon as someone looks into it. */
const place = new Proxy({} as Place, {
  get: () => { throw new Error("The SDK read the context") },
  ownKeys: () => { throw new Error("The SDK looked into the context") },
})

const WITH_CALLER = [
  "listSpaces", "getSpace", "listArtifacts", "getArtifact", "createArtifact", "addVersion", "deleteVersion",
  "deleteArtifact", "keepFiles", "startUpload",
]

/** Notes for each function of the store whether it got the context, wherever its caller is. */
function watching() {
  const system = { id: "acme", name: "Acme" }
  const host: HttpHost<Place> = memoryHost<Place>({
    spaces, tokens: { ada: { person: adaHerself, system, scopes: all, context: place } },
  })
  const got = new Map<string, Set<boolean>>()
  const store = new Proxy(host.store, {
    get: (target, name: keyof ArtifactStore<Place>) => (...args: unknown[]) => {
      if (WITH_CALLER.includes(name)) {
        const first = args[0] as Caller<Place> | { caller: Caller<Place> }
        const caller = "caller" in first ? first.caller : first
        got.set(name, (got.get(name) ?? new Set()).add(caller.context === place))
        const others = args.slice(1).map((arg) => JSON.stringify(arg))
        expect(others.join()).not.toContain("context")
      }
      return (target[name] as (...all: unknown[]) => unknown).apply(target, args)
    },
  })
  return { host: { ...host, store }, got }
}

const expected = new Map(WITH_CALLER.map((name) => [name, new Set([true])]))

it("reaches every function of the store that gets a caller, and nothing else", async () => {
  const { host, got } = watching()
  const artifacts = createArtifacts(host)
  for (const actingAs of ["person", "agent"] as const) {
    const base = { ...ada, context: place }
    const caller: Caller<Place> = actingAs === "person" ? { ...base, actingAs } : { ...base, actingAs, agent: { name: "Helper" } }
    await artifacts.listSpaces(caller)
    const { artifact } = await artifacts.publish(caller, { space: "team", ...page })
    const { id, current } = artifact
    await artifacts.publish(caller, { artifact: id, basedOn: current, ...page, title: "2" })
    const [file] = page.files
    const { sha256 } = await hashContent(file?.content ?? "")
    await artifacts.missing(caller, { space: "team" }, [sha256])
    await artifacts.upload(caller, { space: "team" }, { sha256 }, new Blob([file?.content ?? ""]).stream())
    await artifacts.list(caller)
    await artifacts.get(caller, id)
    await artifacts.listVersions(caller, id)
    await artifacts.readVersion(caller, id, current)
    await artifacts.openFile(caller, id, sha256)
    await artifacts.deleteVersion(caller, id, current)
    await artifacts.deleteArtifact(caller, id)
  }
  expect(got).toEqual(expected)
})

it("comes from the token over HTTP", async () => {
  const { host, got } = watching()
  const handler = createHandler(host)
  const send = async (method: string, path: string, body?: BodyInit) => {
    const headers = { authorization: "Bearer ada", "common-artifacts-for": "person", "idempotency-key": "k" }
    const answer = await handler(new Request(`${host.api}/${path}`, { method, headers, ...(body && { body }) }))
    expect(answer.status, `${method} ${path}`).toBeLessThan(300)
    return answer.status === 204 ? {} : await answer.json() as Record<string, string>
  }
  const { sha256, size } = await hashContent("a")
  const manifest = (title: string) => JSON.stringify({
    format: 1, kind: "file", title, text: "a", entry: "a", files: [{ path: "a", type: "text/plain", size, sha256 }],
  })
  await send("GET", "spaces")
  await send("POST", "spaces/team/missing", JSON.stringify({ sha256: [sha256] }))
  await send("PUT", `spaces/team/files/${sha256}`, "a")
  const { id, current } = await send("POST", "artifacts", JSON.stringify({ space: "team", manifest: manifest("1") }))
  await send("POST", `artifacts/${id}/versions`, JSON.stringify({ basedOn: current, manifest: manifest("2") }))
  await send("GET", "artifacts")
  await send("GET", `artifacts/${id}`)
  await send("DELETE", `artifacts/${id}/versions/${current}`)
  await send("DELETE", `artifacts/${id}`)
  expect(got).toEqual(expected)
})
