import type { FileRef } from "../server/files.ts"
import { after, DAY, same, START, type Kit } from "./host-kit.ts"

type Rule = <Context>(kit: Kit<Context>) => Promise<void>

const keysOf = (files: FileRef[]) => files.map((file) => file.key).sort()

export const publishing: Record<string, Rule> = {
  "a version is added in the order of the checks": async (kit) => {
    const { id } = await kit.create("v1")
    same((await kit.add(id, "v1", "v2")).result, "added", "a version based on the current one")
    same((await kit.deleteVersion(id, "v1")).result, "deleted", "deleting an old version")
    const lacking = (name: string, basedOn: string) => {
      const version = { ...kit.version(name), missing: [kit.id("page")] }
      return kit.store.addVersion(kit.ada, { artifactId: id, basedOn: kit.id(basedOn), version })
    }
    same((await lacking("v1", "other")).result, "gone", "a deleted version comes first")
    same((await lacking("v2", "other")).result, "unchanged", "then the current version again")
    same((await lacking("v3", "other")).result, "conflict", "then another base")
    const missing = { result: "missing_files", sha256: [kit.id("page")] }
    same(await lacking("v3", "v2"), missing, "and missing files last")
    const found = await kit.store.getArtifact(kit.ada, id)
    same(found?.result === "found" && found.artifact.current, kit.id("v2"), "none of them changes anything")
  },

  "a history can go back to an earlier version": async (kit) => {
    const { id } = await kit.create("v1")
    await kit.add(id, "v1", "v2")
    same((await kit.add(id, "v2", "v1")).result, "added", "going back")
    const history = (await kit.history(id)).map((entry) => [entry.id, entry.basedOn])
    const [one, two] = [kit.id("v1"), kit.id("v2")]
    same(history, [[one, two], [two, one], [one, null]], "the history, the newest first")
  },

  "a key of a person creates one artifact": async (kit) => {
    const key = kit.key()
    const [first, again] = [await kit.tryCreate("v1", [], kit.ada, key), await kit.tryCreate("v1", [], kit.ada, key)]
    if (first.result !== "created" || again.result !== "repeated") throw new Error(`${first.result}, ${again.result}`)
    same(again.artifact.id, first.artifact.id, "the same key")
    same((await kit.tryCreate("v1", [], kit.kim, key)).result, "created", "the key of someone else")
    same((await kit.tryCreate("v2", [], kit.ada, key)).result, "key_reused", "the key for something else")
    await kit.deleteArtifact(first.artifact.id)
    same((await kit.tryCreate("v2", [], kit.ada, key)).result, "gone", "the key of a deleted artifact")
    await kit.store.forgetDeletedArtifacts(after(1))
    same((await kit.tryCreate("v2", [], kit.ada, key)).result, "created", "the key of a forgotten artifact")
  },

  "a manifest comes back with the same bytes": async (kit) => {
    const bytes = new TextEncoder().encode('{ "b":1.0,\n"a" : "\u00e9" }')
    const version = { ...kit.version("v1"), manifest: bytes }
    const input = { space: kit.space, version, idempotency: { key: kit.key(), request: "r" } }
    const created = await kit.store.createArtifact(kit.ada, input)
    if (created.result !== "created") throw new Error(created.result)
    const read = await kit.store.getManifest(created.artifact.id, version.id)
    same(read instanceof Uint8Array && [...read], [...bytes], "the manifest")
    same(await kit.store.getManifest(created.artifact.id, kit.id("other")), null, "a version that isn't there")
  },
}

export const deleting: Record<string, Rule> = {
  "a deleted version never comes back, and the current one stays": async (kit) => {
    const { id } = await kit.create("v1")
    same((await kit.deleteVersion(id, "v1")).result, "is_current", "deleting the current version")
    await kit.add(id, "v1", "v2")
    same((await kit.deleteVersion(id, "v1")).result, "deleted", "deleting an old one")
    same(await kit.deleteVersion(id, "v1"), { result: "deleted", unused: [] }, "deleting it again")
    same((await kit.deleteVersion(id, "other")).result, "not_found", "deleting one that isn't there")
    same(await kit.store.getManifest(id, kit.id("v1")), "deleted", "its manifest")
    same((await kit.add(id, "v2", "v1")).result, "gone", "publishing it again")
    same((await kit.history(id)).map((entry) => entry.deleted), [false, true], "the history")
  },

  "deleting frees the files that nothing else uses": async (kit) => {
    const [secret, shared, sent] = [await kit.upload("secret"), await kit.upload("shared"), await kit.upload("sent")]
    const { id } = await kit.create("v1", [secret, shared, sent])
    await kit.add(id, "v1", "v2", [shared])
    await kit.upload("sent", kit.kim)
    const deleted = await kit.deleteVersion(id, "v1")
    same(deleted.result === "deleted" && keysOf(deleted.unused), [secret.key], "the files that are free")
    same(await kit.isThere("secret"), false, "a free file can't be used")
    same(await kit.isThere("shared"), true, "a file of another version stays")
    same(await kit.isThere("sent", kit.kim), true, "a file that someone else is about to use stays")
    same(await kit.store.getFile(id, kit.id("secret")), null, "a file of a deleted version")
  },

  "a deleted artifact is only known as deleted": async (kit) => {
    const { id } = await kit.create("v1", [await kit.upload("page")])
    const deleted = await kit.deleteArtifact(id)
    same(deleted.result === "deleted" && deleted.unused.length, 1, "its files are free")
    const found = await kit.store.getArtifact(kit.ada, id)
    if (found?.result !== "deleted") throw new Error(`getArtifact: expected deleted, got ${found?.result}`)
    const people = [found.createdBy.person?.id, found.deletedBy.person?.id]
    same(people, [kit.ada.person.id, kit.ada.person.id], "who created and deleted it")
    same((await kit.add(id, "v1", "v2")).result, "gone", "a new version of it")
    same(await kit.store.getManifest(id, kit.id("v1")), null, "its manifest")
    await kit.store.forgetDeletedArtifacts(after(1))
    same(await kit.store.getArtifact(kit.ada, id), null, "once it's forgotten")
  },
}

export const files: Record<string, Rule> = {
  "files are only there for those who sent them or can read them": async (kit) => {
    const file = await kit.upload("page")
    same(await kit.isThere("page", kit.kim), false, "for someone else")
    same(await kit.isThere("page", kit.agentOf(kit.ada)), false, "for an agent, if the person sent it")
    const { id } = await kit.create("v1", [file])
    same(await kit.isThere("page", kit.kim), false, "for someone who can't see the artifact")
    await kit.host.share(id, kit.kim, ["read"])
    same(await kit.isThere("page", kit.kim), true, "for someone who can see it")
  },

  "a file stays another day each time someone asks for it": async (kit) => {
    const file = await kit.upload("page")
    same(await kit.isThere("page", kit.ada, after(1)), true, "after a day")
    same(await kit.store.markUnusedFiles({ before: after(1), limit: 9 }), [], "cleaning up")
    const { id } = await kit.create("v1", [file])
    same(await kit.isThere("page", kit.ada, after(2)), true, "in an artifact")
    same(await kit.deleteArtifact(id, kit.ada, after(2)), { result: "deleted", unused: [] }, "deleting the artifact")
    same(keysOf(await kit.store.markUnusedFiles({ before: after(3), limit: 9 })), [file.key], "a day later")
    same(await kit.isThere("page", kit.ada, after(3)), false, "a marked file")
  },

  "a file that was cleaned up during a push is missing": async (kit) => {
    const file = await kit.upload("page")
    same(await kit.store.markUnusedFiles({ before: START, limit: 9 }), [], "cleaning up too early")
    const unused = await kit.store.markUnusedFiles({ before: after(1), limit: 9 })
    same(keysOf(unused), [file.key], "cleaning up")
    same(keysOf(await kit.store.markUnusedFiles({ before: after(1), limit: 9 })), [file.key], "until it's forgotten")
    same(await kit.tryCreate("v1", [file]), { result: "missing_files", sha256: [file.sha256] }, "publishing it")
    const again = await kit.upload("page", kit.ada, after(1))
    await kit.store.forgetFiles([...unused, again])
    same((await kit.create("v1", [again])).current, kit.id("v1"), "sending it again")
    same(await kit.store.markUnusedFiles({ before: after(9), limit: 9 }), [], "a file of a version")
  },

  "files in use don't keep others from being cleaned up": async (kit) => {
    for (const name of ["a", "b", "c"]) await kit.create(name, [await kit.upload(name)])
    const old = await kit.upload("old", kit.ada, new Date(START.getTime() + DAY / 2))
    same(keysOf(await kit.store.markUnusedFiles({ before: after(1), limit: 1 })), [old.key], "with a limit of 1")
  },

  "content is there once, and only if it was sent in time": async (kit) => {
    const first = await kit.upload("page")
    same((await kit.upload("page", kit.kim)).key, first.key, "the same content again")
    const late = await kit.start("late")
    same(await kit.isThere("late"), false, "a file that isn't complete")
    await kit.store.markUnusedFiles({ before: after(1), limit: 9 })
    same(await kit.store.finishUpload(late, 5), "expired", "a file that took too long")
  },
}

export const lists: Record<string, Rule> = {
  "a list has full pages, the most recently changed first": async (kit) => {
    const { id } = await kit.create("a")
    for (const name of ["b", "c", "d"]) await kit.create(name, [], name === "c" ? kit.kim : kit.ada)
    await kit.add(id, "a", "a2")
    const first = await kit.store.listArtifacts(kit.ada, { limit: 2, space: kit.space.id })
    same(first.items.map(({ artifact }) => artifact.title), ["a2", "d"], "the first page")
    if (first.next === undefined) throw new Error("There must be a second page")
    const second = await kit.store.listArtifacts(kit.ada, { limit: 2, cursor: first.next })
    same(second.items.map(({ artifact }) => artifact.title), ["b"], "the second page, without that of someone else")
    same(second.next, undefined, "the last page")
    const code = await kit.store.listArtifacts(kit.ada, { limit: 2, cursor: "?" }).then(() => "none", codeOf)
    same(code, "invalid", "a cursor that isn't one")
    same((await kit.store.listArtifacts(kit.ada, { limit: 2, space: "none" })).items, [], "a space that isn't there")
  },

  "an ID can be any text": async (kit) => {
    for (const id of ["", "' OR 1=1", "../a", "\u{1f4c8}", "9".repeat(500), crypto.randomUUID()]) {
      same(await kit.store.getArtifact(kit.ada, id), null, `the artifact "${id}"`)
      same(await kit.store.getSpace(kit.ada, id), null, `the space "${id}"`)
    }
  },
}

const codeOf = (error: unknown) =>
  typeof error === "object" && error !== null && "code" in error ? error.code : String(error)
