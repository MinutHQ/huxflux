import { same } from "./host-kit.ts"
import { check, refused, type Row, type Version } from "./server-answers.ts"
import { fileOf, fresh, hashOf, manifestOf, pathOf } from "./server-kit.ts"
import type { Rules } from "./server-rules.ts"

/** Each is wrong in one way. The files are there, so nothing else can be the reason. */
const wrongManifests = (file: ReturnType<typeof fileOf>): Record<string, string> => ({
  "no JSON": "{",
  "a list": "[]",
  "another format": manifestOf("a", [file], { format: 2 }),
  "an empty title": manifestOf("", [file]),
  "an empty text": manifestOf("a", [file], { text: "" }),
  "an empty kind": manifestOf("a", [file], { kind: "" }),
  "an entry that isn't there": manifestOf("a", [file], { entry: "other" }),
  "a preview that isn't there": manifestOf("a", [file], { preview: "other" }),
  "a path twice": manifestOf("a", [file, file]),
  "a title twice": manifestOf("a", [file]).replace("{", '{ "title": "b",'),
  "a size twice": manifestOf("a", [file]).replace('"size"', '"size": 1, "size"'),
  "a hash in capitals": manifestOf("a", [{ ...file, sha256: file.sha256.toUpperCase() }]),
  "a size that isn't whole": manifestOf("a", [file]).replace(`"size": ${file.size}`, '"size": 1.5'),
  ...Object.fromEntries(["../a", "/a", "a//b", "a/./b", "a\\b", "c:a", "a\u0000", ""].map((path) =>
    [`the path ${JSON.stringify(path)}`, manifestOf("a", [{ ...file, path }], { entry: path })])),
})

export const pushing: Rules = {
  "only files that aren't there are missing": {
    needs: ["push"],
    async run(kit) {
      const [one, two] = [fresh(), fresh()]
      const space = kit.spaceOf()
      same((await kit.missing(space, [hashOf(one), hashOf(two)])).sort(), [hashOf(one), hashOf(two)].sort(), "at first")
      ;(await kit.put(space, one)).is(204, "sending a file")
      ;(await kit.put(space, one)).is(204, "sending it again")
      same(await kit.missing(space, [hashOf(one), hashOf(two)]), [hashOf(two)], "after sending one")
      const most = Array.from({ length: Math.min(kit.description.limits.files, 2000) }, () => hashOf(fresh()))
      same((await kit.missing(space, most)).length, most.length, "as many files as limits.files")
    },
  },

  "a file with another hash is refused": {
    needs: ["push"],
    async run(kit) {
      const [content, other] = [fresh(), fresh()]
      const answer = await kit.send("PUT", `${kit.spaceOf()}/files/${hashOf(content)}`, { body: other })
      refused(answer, "invalid", "a file with another hash")
      same((await kit.missing(kit.spaceOf(), [hashOf(content), hashOf(other)])).length, 2, "missing files")
    },
  },

  "a new artifact is there as it was sent": {
    needs: ["push"],
    async run(kit) {
      const file = await kit.upload("a.txt", fresh())
      const manifest = manifestOf(fresh(), [file], { kind: "com.acme.molecule" })
      const row = (await kit.tryCreate(manifest)).is(201, "a new artifact").json<Row>()
      same([row.current, row.kind, row.space], [hashOf(manifest), "com.acme.molecule", kit.me.space], "current, kind and space")
      same(await kit.artifact(row.id), row, "the artifact")
      same((await kit.get(`${pathOf(row.id)}/versions/${row.current}`)).text, manifest, "the manifest")
    },
  },

  "a key creates one artifact, and is for one request": {
    needs: ["push"],
    async run(kit) {
      const key = fresh()
      const manifest = manifestOf(fresh(), [await kit.upload("a.txt", fresh())])
      const { id } = (await kit.tryCreate(manifest, key)).is(201, "the first time").json<Row>()
      same((await kit.tryCreate(manifest, key)).is(200, "the second time").json<Row>().id, id, "the artifact")
      const other = manifestOf(fresh(), [await kit.upload("a.txt", fresh())])
      refused(await kit.tryCreate(other, key), "invalid", "the key with another manifest")
      refused(await kit.post("artifacts", { space: kit.me.space, manifest }), "invalid", "no Idempotency-Key")
      ;(await kit.delete(pathOf(id))).is(204, "deleting the artifact")
      refused(await kit.tryCreate(manifest, key), "gone", "the key of a deleted artifact")
    },
  },

  "nothing is overwritten": {
    needs: ["push"],
    async run(kit) {
      const file = await kit.upload("a.txt", fresh())
      const row = await kit.create()
      const manifest = manifestOf(fresh(), [file])
      const next = (await kit.add(row, row.current, manifest)).is(201, "a new version").json<Row>()
      same(next.current, hashOf(manifest), "the current version")
      for (const basedOn of [row.current, null, hashOf(fresh())]) {
        const problem = refused(await kit.add(row, basedOn, manifestOf(fresh(), [file])), "conflict", `based on ${basedOn}`)
        same([problem.current, problem.updatedBy], [next.current, next.updatedBy], "current and updatedBy")
        same((await kit.add(row, basedOn, manifest)).is(200, "the same version").json<Row>().current, next.current, "current")
      }
      same((await kit.all(`${pathOf(row.id)}/versions`)).length, 2, "entries in the history")
    },
  },

  "of several reasons, the first counts": {
    needs: ["push"],
    async run(kit) {
      const [first, absent] = [await kit.create(), fileOf("b.txt", fresh())]
      const incomplete = manifestOf(fresh(), [absent])
      const missing = refused(await kit.add(first, first.current, incomplete), "missing_files", "a file that wasn't sent")
      same(missing.sha256, [absent.sha256], "sha256")
      const second = await kit.next(first)
      refused(await kit.add(first, first.current, incomplete), "conflict", "an old base and a missing file")
      const deleted = (await kit.get(`${pathOf(first.id)}/versions/${first.current}`)).text
      ;(await kit.delete(`${pathOf(first.id)}/versions/${first.current}`)).is(204, "deleting a version")
      refused(await kit.add(first, null, deleted), "gone", "a deleted version with an old base")
      same((await kit.artifact(first.id)).current, second.current, "the current version")
    },
  },

  "nothing is saved without all of its files": {
    needs: ["push"],
    async run(kit) {
      const content = fresh()
      const there = await kit.upload("a.txt", content)
      const absent = fileOf("b.txt", fresh())
      const problem = refused(await kit.tryCreate(manifestOf(fresh(), [there, absent])), "missing_files", "a missing file")
      same(problem.sha256, [absent.sha256], "sha256")
      const wrong = manifestOf(fresh(), [{ ...there, size: there.size + 1 }])
      refused(await kit.tryCreate(wrong), "invalid", "a file with another size")
    },
  },

  "a wrong manifest is refused": {
    needs: ["push"],
    async run(kit) {
      const file = await kit.upload("a.txt", fresh())
      const row = await kit.create()
      for (const [what, manifest] of Object.entries(wrongManifests(file))) {
        refused(await kit.tryCreate(manifest), "invalid", `a new artifact with ${what}`)
        refused(await kit.add(row, row.current, manifest), "invalid", `a new version with ${what}`)
      }
      refused(await kit.post("artifacts", { space: kit.me.space, manifest: {} }, { headers: { "idempotency-key": fresh() } }),
        "invalid", "a manifest that isn't a text")
    },
  },

  "limits count before anything is sent": {
    needs: ["push"],
    async run(kit) {
      const { files, fileBytes } = kit.description.limits
      const large = { ...fileOf("a", fresh()), size: fileBytes + 1 }
      refused(await kit.tryCreate(manifestOf(fresh(), [large])), "too_large", "a file above limits.fileBytes")
      if (files > 5000) return
      const file = await kit.upload("a.txt", "")
      const many = Array.from({ length: files + 1 }, (_, index) => ({ ...file, path: `${index}` }))
      refused(await kit.tryCreate(manifestOf(fresh(), many)), "too_large", "more files than limits.files")
    },
  },
}

export const deleting: Rules = {
  "a deleted version is gone, with the files that only it used": {
    needs: ["push"],
    async run(kit) {
      const shared = await kit.upload("shared.txt", fresh())
      const only = await kit.upload("only.txt", fresh())
      const [one, two] = [manifestOf("1", [shared, only]), manifestOf("2", [shared])]
      const row = (await kit.tryCreate(one)).is(201, "a new artifact").json<Row>()
      refused(await kit.delete(`${pathOf(row.id)}/versions/${row.current}`), "conflict", "deleting the current version")
      ;(await kit.add(row, row.current, two)).is(201, "a clean version")
      ;(await kit.delete(`${pathOf(row.id)}/versions/${row.current}`)).is(204, "deleting the old version")
      refused(await kit.get(`${pathOf(row.id)}/versions/${row.current}`), "gone", "the deleted version")
      refused(await kit.get(`${pathOf(row.id)}/files/${only.sha256}`), "not_found", "a file that only it used")
      ;(await kit.file(`${pathOf(row.id)}/files/${shared.sha256}`)).is(200, "a file that another version uses")
      const history = await kit.all<Version>(`${pathOf(row.id)}/versions`)
      same(history.map(({ id, deleted = false }) => [id, deleted]), [[hashOf(two), false], [hashOf(one), true]], "the history")
    },
  },

  "a deleted artifact is gone": {
    needs: ["push"],
    async run(kit) {
      const { id, current } = await kit.create()
      ;(await kit.delete(pathOf(id))).is(204, "deleting an artifact")
      ;(await kit.delete(pathOf(id))).is(204, "deleting it again")
      for (const path of ["", "/versions", `/versions/${current}`]) refused(await kit.get(pathOf(id) + path), "gone", `the artifact${path}`)
      check(!(await kit.all<Row>("artifacts")).some((row) => row.id === id), "the list still has the deleted artifact")
      refused(await kit.delete(pathOf(fresh())), "not_found", "deleting something that never existed")
    },
  },
}
