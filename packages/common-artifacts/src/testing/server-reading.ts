import { sha256 } from "../format/sha256.ts"
import { same } from "./host-kit.ts"
import { check, refused, type Row, type Version } from "./server-answers.ts"
import { fresh, hashOf, manifestOf, pathOf, type ServerKit } from "./server-kit.ts"
import type { Rules } from "./server-rules.ts"

const isText = (value: unknown): boolean => typeof value === "string" && value !== ""
const isDate = (value: unknown): boolean => typeof value === "string" && /T.*(Z|[+-]\d\d:\d\d)$/.test(value) && !Number.isNaN(Date.parse(value))
const RIGHTS = ["read", "use", "comment", "write"]

function checkRow(row: Row): void {
  check(isText(row.id) && isText(row.title) && isText(row.kind), "an artifact needs id, title and kind")
  check(/^[0-9a-f]{64}$/.test(row.current), "current: must be the ID of a version")
  check(isDate(row.updatedAt), `updatedAt: must be a time with its zone, got ${row.updatedAt}`)
  const { can, agents, visibleTo } = row.access
  check(can.includes("read") && can.every((right) => RIGHTS.includes(right)), `access.can: got ${can.join()}`)
  check(agents.every((right) => can.includes(right)), "access.agents: must never be more than access.can")
  check(["private", "shared", "public"].includes(visibleTo), `access.visibleTo: got ${visibleTo}`)
}

async function wellKnown({ description, api, server }: ServerKit) {
  const entered = new URL(server.address)
  check(description.versions.includes(1), "versions: must have 1")
  check(isText(description.name), "name: must not be empty")
  same(api.origin, entered.origin, "the origin of the API")
  check(api.protocol === "https:" || ["localhost", "127.0.0.1", "[::1]"].includes(api.hostname), "HTTPS is required")
  for (const limit of ["fileBytes", "versionBytes", "files", "manifestBytes"] as const) {
    check(description.limits[limit] > 0, `limits.${limit}: must be a number`)
  }
}

export const connecting: Rules = {
  "a server describes itself to anyone": { run: wellKnown },

  "without a token that is valid, nothing is told": {
    async run(kit) {
      const sent = [{ who: null }, { who: { token: fresh(), space: "" } }]
      for (const sending of sent) {
        for (const path of ["me", "spaces", "artifacts", pathOf(fresh()), fresh(), "artifacts/%ff"]) {
          refused(await kit.get(path, sending), "not_signed_in", `GET ${path}`)
        }
      }
    },
  },

  "whoever has to sign in with OAuth hears how": {
    needs: ["oauth"],
    async run(kit) {
      const header = (await kit.get("me", { who: null })).headers.get("www-authenticate") ?? ""
      const address = /^Bearer\b.*\bresource_metadata="([^"]+)"/i.exec(header)?.[1]
      if (!address) throw new Error(`WWW-Authenticate: must have resource_metadata, got "${header}"`)
      const resource = (await kit.get(address, { who: null, as: null })).is(200, "resource metadata")
      const servers = resource.json<{ authorization_servers?: string[] }>().authorization_servers ?? []
      check(servers.length > 0, "authorization_servers: must name at least one")
    },
  },

  "the person can see who they are": {
    async run(kit) {
      const me = (await kit.get("me")).is(200, "me").json<{ id: string; name: string }>()
      check(isText(me.id) && isText(me.name), "me: needs id and name")
    },
  },

  "an address or a method that doesn't exist is not found": {
    async run(kit) {
      for (const path of [fresh(), `me/${fresh()}`, `${pathOf(fresh())}/${fresh()}`]) refused(await kit.get(path), "not_found", path)
      refused(await kit.send("PATCH", "me"), "not_found", "PATCH me")
    },
  },

  "errors always have the same form": {
    async run(kit) {
      const letters = await kit.get("artifacts/%ff")
      refused(letters, letters.status === 400 ? "invalid" : "not_found", "an address with a letter that isn't one")
      const space = encodeURIComponent(kit.me.space)
      const twice = await kit.get(`artifacts?space=${space}&space=${space}`)
      if (twice.status !== 200) refused(twice, "invalid", "a parameter that is there twice")
      refused(await kit.get("me", { headers: { "common-artifacts-for": "people" } }), "invalid", "Common-Artifacts-For")
    },
  },
}

export const reading: Rules = {
  "spaces have a name, and say whether one can create something there": {
    async run(kit) {
      const spaces = await kit.all<{ id: string; name: string; canPush: boolean }>("spaces")
      check(spaces.length > 0, "a server without places has to return one")
      check(spaces.every(({ id, name }) => isText(id) && isText(name)), "a space needs id and name")
      if (kit.description.features.includes("push")) {
        same(spaces.find(({ id }) => id === kit.me.space)?.canPush, true, "canPush in the space for the tests")
      }
    },
  },

  "a space that isn't there is not found": {
    async run(kit) {
      refused(await kit.get(`artifacts?space=${fresh()}`), "not_found", "the artifacts of an unknown space")
    },
  },

  "an artifact looks the same on its own and in lists": {
    async run(kit) {
      const { id } = await kit.sample()
      const row = await kit.artifact(id)
      checkRow(row)
      same((await kit.all<Row>("artifacts")).find((one) => one.id === id), row, "the artifact in the list")
      same((await kit.get(pathOf(id))).type(), "application/json", "the type of the answer")
    },
  },

  "lists have the most recently changed first, and each artifact once": {
    needs: ["push"],
    async run(kit) {
      const rows = [await kit.create(), await kit.create(), await kit.create()]
      const [first] = rows
      if (first) await kit.next(first)
      const expected = [rows[0]?.id, rows[2]?.id, rows[1]?.id]
      const space = encodeURIComponent(kit.me.space)
      for (const path of ["artifacts", `artifacts?space=${space}`]) {
        const ids = (await kit.all<Row>(path)).map(({ id }) => id)
        same(ids.filter((id) => expected.includes(id)), expected, path)
      }
    },
  },

  "a version comes back with its exact bytes": {
    async run(kit) {
      const { id, current } = await kit.sample()
      const manifest = (await kit.get(`${pathOf(id)}/versions/${current}`)).is(200, "a manifest")
      same(sha256(manifest.bytes), current, "the hash of the manifest")
      const unknown = hashOf(fresh())
      refused(await kit.get(`${pathOf(id)}/versions/${unknown}`), "not_found", "an unknown version")
      refused(await kit.get(`${pathOf(id)}/files/${unknown}`), "not_found", "an unknown file")
      refused(await kit.get(`${pathOf(id)}/files/x`), "invalid", "a file with a name that isn't a hash")
    },
  },

  "the history has every version, also one that comes back": {
    needs: ["push"],
    async run(kit) {
      const file = await kit.upload("a.txt", fresh())
      const [one, two] = [manifestOf("1", [file]), manifestOf("2", [file])]
      const row = (await kit.tryCreate(one)).is(201, "a new artifact").json<Row>()
      const [a, b] = [hashOf(one), hashOf(two)]
      ;(await kit.add(row, a, two)).is(201, "the second version")
      ;(await kit.add(row, b, one)).is(201, "going back")
      const history = await kit.all<Version>(`${pathOf(row.id)}/versions`)
      same(history.map(({ id, basedOn }) => [id, basedOn]), [[a, b], [b, a], [a, null]], "the history")
      check(history.every(({ createdAt }) => isDate(createdAt)), "createdAt: must be a time with its zone")
      same((await kit.artifact(row.id)).current, a, "the current version")
    },
  },

  "files are safe to open in a browser": {
    async run(kit) {
      const { id, file } = await kit.sampleFile()
      const direct = await kit.get(`${pathOf(id)}/files/${file.sha256}`)
      const answer = direct.status === 307 ? await kit.file(`${pathOf(id)}/files/${file.sha256}`) : direct
      same(sha256(answer.is(200, "a file").bytes), file.sha256, "the hash of the file")
      if (direct.status === 307) return
      same(answer.type(), "application/octet-stream", "content-type")
      same(answer.headers.get("x-content-type-options"), "nosniff", "x-content-type-options")
      check(/^attachment\b/i.test(answer.headers.get("content-disposition") ?? ""), "content-disposition: must be attachment")
    },
  },

  "a part of a file is the right one": {
    needs: ["push"],
    async run(kit) {
      const content = `0123456789${fresh()}`
      const { id } = await kit.create(content)
      const answer = await kit.file(`${pathOf(id)}/files/${hashOf(content)}`, { headers: { range: "bytes=2-5" } })
      if (answer.status === 200) return same(answer.text, content, "a server without ranges sends everything")
      answer.is(206, "a range")
      same(answer.text, "2345", "the part")
      same(answer.headers.get("content-range"), `bytes 2-5/${content.length}`, "content-range")
      const outside = await kit.file(`${pathOf(id)}/files/${hashOf(content)}`, { headers: { range: "bytes=9999-" } })
      same(outside.headers.get("content-range"), `bytes */${content.length}`, "content-range of a part that isn't there")
      refused(outside, "invalid_range", "a part that isn't there")
    },
  },

  "an ETag saves sending it again": {
    async run(kit) {
      const { id } = await kit.sample()
      const tag = (await kit.get(pathOf(id))).headers.get("etag")
      if (!tag) throw new Error("etag: is missing")
      const again = await kit.get(pathOf(id), { headers: { "if-none-match": tag } })
      same(again.is(304, "if-none-match").bytes.length, 0, "the size of the answer")
      if (kit.description.features.includes("push")) {
        const row = await kit.create()
        const before = (await kit.get(pathOf(row.id))).headers.get("etag") ?? ""
        await kit.next(row)
        const after = await kit.get(pathOf(row.id), { headers: { "if-none-match": before } })
        after.is(200, "after a new version")
      }
    },
  },
}
