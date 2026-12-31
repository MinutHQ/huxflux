import { beforeEach, expect, it } from "vitest"

import { HOME, Net, page, textOf, why } from "./client.fixture.ts"
import { createClient, nameOf, type Client } from "./index.ts"

let net: Net
let client: Client

beforeEach(async () => {
  net = new Net()
  client = await net.client()
})

it("finds a home, and shows who one is there", async () => {
  expect(await net.home()).toEqual({
    address: HOME, name: "Memory", api: `${HOME}/common-artifacts/v1/`, features: ["push", "comments", "data", "public"], auth: ["token"],
    limits: { fileBytes: 50 << 20, versionBytes: 50 << 20, files: 500, manifestBytes: 1 << 20, recordBytes: 1 << 16, records: 10_000 },
  })
  expect(net.seen.map(({ token }) => token)).toEqual([null, null])
  expect((await client.me()).name).toBe("Someone")
  expect(await client.listSpaces()).toEqual({ items: [{ id: "team/1", name: "Team", canPush: true }] })
})

it("publishes, lists and reads", async () => {
  const { result, artifact } = await client.publish({ space: "team/1", ...page("<p>1") })
  expect(result).toBe("created")
  expect(artifact).toMatchObject({ title: "Sales", space: "team/1", access: { can: ["read", "use", "comment", "write"] } })
  const next = await client.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2") })
  expect(next.result).toBe("added")
  expect((await client.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("<p>2") })).result).toBe("unchanged")

  expect((await client.list({ space: "team/1" })).items.map(({ id }) => id)).toEqual([artifact.id])
  const versions = await client.listVersions(artifact.id)
  expect(versions.items.map(({ id, basedOn }) => [id, basedOn])).toEqual([[next.artifact.current, artifact.current], [artifact.current, null]])
  const { manifest } = await client.readVersion(artifact.id, artifact.current)
  const [file] = manifest.files
  if (!file) throw new Error("There must be a file")
  expect(await textOf(await client.openFile(artifact.id, file))).toBe("<p>1")

  await client.deleteVersion(artifact.id, artifact.current)
  expect((await client.listVersions(artifact.id)).items.map(({ deleted }) => deleted)).toEqual([false, true])
  expect(await why(client.readVersion(artifact.id, artifact.current))).toBe("gone")
  await client.deleteArtifact(artifact.id)
  expect(await why(client.get(artifact.id))).toBe("gone")
})

it("goes through all pages", async () => {
  for (let index = 0; index < 51; index++) await client.publish({ space: "team/1", ...page("same", `${index}`) })
  const first = await client.list()
  const second = await client.list(first.next === undefined ? {} : { cursor: first.next })
  expect([first.items.length, second.items.length, second.next]).toEqual([50, 1, undefined])
})

it("asks again before showing a copy", async () => {
  const { id } = (await client.publish({ space: "team/1", ...page("1") })).artifact
  const kim = await net.client({ token: "kim-token" })
  net.host.store.share(id, "u-kim", ["read"])
  const artifact = await kim.get(id)
  expect(await kim.refresh(artifact)).toBe(artifact)
  net.host.store.share(id, "u-kim", ["read", "comment"])
  expect((await kim.refresh(artifact)).access.can).toEqual(["read", "comment"])
  net.host.store.share(id, "u-kim", [])
  expect(await why(kim.refresh(artifact))).toBe("not_found")
})

it("says for whom each request is", async () => {
  const { id } = (await client.publish({ space: "team/1", ...page("1") })).artifact
  net.host.store.share(id, "u-kim", ["read"], [])
  const agent = await net.client({ token: "kim-token", actingAs: "agent", agent: "R\u00e9port agent\ud800" })
  expect(await why(agent.get(id))).toBe("not_found")
  expect((await (await net.client({ token: "kim-token" })).get(id)).title).toBe("Sales")
  const { artifact } = await agent.publish({ space: "team/1", ...page("2") })
  expect(nameOf(artifact.updatedBy ?? {})).toBe("R\u00e9port agent, on behalf of Someone")
  const toApi = net.seen.filter(({ url }) => !url.includes(".well-known"))
  expect(new Set(toApi.map(({ headers }) => headers.get("common-artifacts-for")))).toEqual(new Set(["person", "agent"]))
})

it("reads what is public without signing in", async () => {
  const { id } = (await client.publish({ space: "team/1", ...page("1") })).artifact
  const anyone = createClient({ home: await net.home(), fetch: net.fetch, actingAs: "person" })
  expect(await why(anyone.get(id))).toBe("not_signed_in")
  net.host.store.setPublic(id, true)
  expect((await anyone.get(id)).me).toBeUndefined()
})

it("has the refusals of the home, with their details", async () => {
  const { artifact } = await client.publish({ space: "team/1", ...page("1") })
  await client.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("2") })
  const late = client.publish({ artifact: artifact.id, basedOn: artifact.current, ...page("3") })
  const { current } = await client.get(artifact.id)
  await expect(late).rejects.toMatchObject({ code: "conflict", details: { current, updatedBy: { person: { id: artifact.me } } } })
  expect(await why((await net.client({ token: "wrong" })).me())).toBe("not_signed_in")
  expect(await why((await net.client({ token: "kim-token" })).deleteArtifact(artifact.id))).toBe("not_found")
})
