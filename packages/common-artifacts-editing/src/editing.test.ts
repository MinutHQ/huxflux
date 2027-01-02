import { createArtifacts, type Caller } from "@common-artifacts/sdk/server"
import { memoryHost } from "@common-artifacts/sdk/testing"
import { LoroDoc, VersionVector, type JsonSchema, type PeerID } from "loro-crdt/base64"
import { afterEach, describe, expect, it } from "vitest"

import { Editing } from "./editing.ts"
import { answerEditing } from "./http.ts"
import type { News, Opened } from "./messages.ts"

const person = (name: string): Caller => ({ actingAs: "person", person: { id: name.toLowerCase(), name } })
const ADA = person("Ada")
const GRACE = person("Grace")
const AGENT: Caller = { ...ADA, actingAs: "agent", agent: { name: "Helper" } }
const PAGE = "<!doctype html><title>Trip</title><h1>Trip</h1><p>We leave on Friday.</p><p>Bring a tent.</p>"
const places: Editing[] = []
afterEach(async () => void (await Promise.all(places.splice(0).map((one) => one.close()))))

async function home(files: Record<string, string>, timing = {}) {
  const host = memoryHost({ spaces: [{ id: "team", name: "Team", fileScope: "team", members: ["ada", "grace"] }] })
  const artifacts = createArtifacts(host)
  const packed = Object.entries(files).map(([path, content]) => ({ path, content }))
  const { artifact } = await artifacts.publish(ADA, { space: "team", title: "Trip", text: "A trip", files: packed })
  host.store.share(artifact.id, "grace", ["read", "write"])
  const editing = new Editing({ artifacts, timing })
  places.push(editing)
  const content = async () => {
    const { current } = await artifacts.get(ADA, artifact.id)
    const { manifest } = await artifacts.readVersion(ADA, artifact.id, current)
    const entry = manifest.files.find((file) => file.path === manifest.entry)
    const stream = await (await artifacts.openFile(ADA, artifact.id, entry?.sha256 ?? "")).read()
    return new Response(stream).text()
  }
  return { host, artifacts, editing, id: artifact.id, first: artifact.current, content }
}

/** An editor as another program would write one. */
class Writer {
  doc = new LoroDoc()
  news: News[] = []
  opened!: Opened
  readonly editing: Editing
  readonly id: string
  readonly caller: Caller

  constructor(editing: Editing, id: string, caller: Caller) {
    this.editing = editing
    this.id = id
    this.caller = caller
  }

  async open(opening = {}) {
    const { opened, leave } = await this.editing.open(this.caller, this.id, opening, "Test", (news) => {
      this.news.push(news)
      if (news.type === "changed") this.doc.import(Buffer.from(news.changes, "base64"))
    })
    this.opened = opened
    this.doc.import(Buffer.from(opened.changes, "base64"))
    this.doc.setPeerId(opened.editor as PeerID)
    return leave
  }

  get text() {
    return this.doc.getText("text").toString()
  }

  get seat() {
    return { artifact: this.id, document: this.opened.document, editor: this.opened.editor }
  }

  write(at: string, added: string): string {
    const from = this.doc.oplogVersion()
    const text = this.doc.getText("text")
    text.insert(text.toString().indexOf(at) + at.length, added)
    this.doc.commit()
    return JSON.stringify(this.doc.exportJsonUpdates(from, undefined, false) satisfies JsonSchema)
  }

  async type(at: string, added: string) {
    await this.editing.change(this.caller, this.seat, this.write(at, added))
  }
}

async function writer(editing: Editing, id: string, caller: Caller) {
  const one = new Writer(editing, id, caller)
  await one.open()
  return one
}

describe("editing together", () => {
  it("gives everybody the same text, and makes a version by whoever wrote last", async () => {
    const { artifacts, editing, id, first, content } = await home({ "trip.md": "# Trip\n\nFriday\n" })
    const [ada, grace] = [await writer(editing, id, ADA), await writer(editing, id, GRACE)]
    expect(grace.opened.people.map((one) => one.by.person?.name)).toEqual(["Ada"])
    await Promise.all([ada.type("# Trip", " to the lake"), grace.type("Friday", " at four")])
    expect(ada.text).toBe("# Trip to the lake\n\nFriday at four\n")
    expect(grace.text).toBe(ada.text)
    await editing.save(id)
    expect(await content()).toBe(ada.text)
    const artifact = await artifacts.get(ADA, id)
    expect(artifact.current).not.toBe(first)
    expect(artifact.updatedBy.person?.name).toBe("Grace")
    expect(ada.news.at(-1)).toEqual({ type: "saved", version: artifact.current })
    await editing.save(id)
    expect((await artifacts.get(ADA, id)).current).toBe(artifact.current)
  })

  it("keeps what people wrote while an agent worked on an earlier version", async () => {
    const { artifacts, editing, id, first, content } = await home({ "trip.md": "# Trip\n\nFriday\n" })
    const ada = await writer(editing, id, ADA)
    await ada.type("Friday", " at four")
    const files = [{ path: "trip.md", content: "# The trip\n\nFriday\n\nBring a tent.\n" }]
    await editing.publish(AGENT, { artifact: id, basedOn: first, title: "The trip", text: "A trip", files })
    expect(ada.text).toBe("# The trip\n\nFriday at four\n\nBring a tent.\n")
    expect(await content()).toBe(ada.text)
    const { items } = await artifacts.listVersions(ADA, id)
    expect(items.map((one) => one.by.agent?.name ?? one.by.person?.name)).toEqual(["Helper", "Ada", "Ada"])
  })

  it("merges pages by their parts", async () => {
    const { editing, id, first, content } = await home({ "index.html": PAGE, "a.css": "p{}" })
    const files = (page: string) => [{ path: "index.html", content: page }]
    const change = (page: string) => editing.publish(AGENT, { artifact: id, basedOn: first, title: "Trip", text: "A trip", files: files(page) })
    await change(PAGE.replace("Friday", "Sunday"))
    await change(PAGE.replace("a tent", "two tents"))
    expect(await content()).toBe(PAGE.replace("Friday", "Sunday").replace("a tent", "two tents"))
  })

  it("takes in a version that was published in another way", async () => {
    const { artifacts, editing, id, first } = await home({ "trip.md": "One\n\nTwo\n" })
    const ada = await writer(editing, id, ADA)
    await ada.type("Two", "!")
    await artifacts.publish(GRACE, { artifact: id, basedOn: first, title: "Trip", text: "A trip", files: [{ path: "trip.md", content: "One?\n\nTwo\n" }] })
    await editing.save(id)
    expect(ada.text).toBe("One?\n\nTwo!\n")
  })

  it("lets an editor come back with what it wrote meanwhile", async () => {
    const { editing, id } = await home({ "trip.md": "One\n" })
    const [ada, grace] = [await writer(editing, id, ADA), await writer(editing, id, GRACE)]
    const seat = ada.seat
    const has = ada.doc.oplogVersion().encode()
    const late = ada.write("One", " more")
    await grace.type("One\n", "Two\n")
    await ada.open({ document: seat.document, editor: seat.editor, has })
    expect(ada.opened.editor).toBe(seat.editor)
    expect(VersionVector.decode(Buffer.from(ada.opened.known, "base64")).get(seat.editor as PeerID) ?? 0).toBe(0)
    await editing.change(ADA, ada.seat, late)
    await editing.change(ADA, ada.seat, late)
    expect(grace.text).toBe("One more\nTwo\n")
    expect(ada.text).toBe(grace.text)
    expect(ada.news.some((one) => one.type === "closed" && one.code === "replaced")).toBe(true)
  })

  it("refuses strangers, others in this seat, and people who lost access", async () => {
    const { host, editing, id } = await home({ "trip.md": "One\n" })
    await expect(writer(editing, id, person("Eve"))).rejects.toMatchObject({ code: "not_found" })
    const [ada, grace] = [await writer(editing, id, ADA), await writer(editing, id, GRACE)]
    await expect(editing.change(GRACE, ada.seat, ada.write("One", "!"))).rejects.toMatchObject({ code: "not_open" })
    host.store.share(id, "grace", ["read"])
    await expect(grace.type("One", "?")).rejects.toMatchObject({ code: "not_allowed" })
    await editing.checkAccess(id)
    expect(grace.news.at(-1)).toMatchObject({ type: "closed", code: "not_allowed", again: false })
  })

  it("saves by itself after the last one has left", async () => {
    const { editing, id, content } = await home({ "trip.md": "One\n" }, { goneMs: 0 })
    const ada = new Writer(editing, id, ADA)
    const leave = await ada.open()
    await ada.type("One", "!")
    leave()
    await expect.poll(content, { timeout: 5000 }).toBe("One!\n")
  })

  it("only edits documents and pages", async () => {
    const { editing, id } = await home({ "a.png": "no picture" })
    await expect(writer(editing, id, ADA)).rejects.toMatchObject({ code: "not_editable" })
  })
})

describe("over HTTP", () => {
  const ask = (editing: Editing, id: string, rest: string, body?: unknown, signal?: AbortSignal) => {
    const init = body === undefined ? {} : { method: "POST", body: JSON.stringify(body) }
    const request = new Request(`http://home.example/${rest}`, { ...init, ...(signal && { signal }) })
    return answerEditing(editing, { request, caller: ADA, artifact: id, rest })
  }

  it("streams what happens, and ends with the request", async () => {
    const { editing, id } = await home({ "trip.md": "One\n" })
    const away = new AbortController()
    const answer = await ask(editing, id, "", undefined, away.signal)
    expect(answer.headers.get("content-type")).toBe("text/event-stream")
    const reader = answer.body!.pipeThrough(new TextDecoderStream()).getReader()
    const first = (await reader.read()).value ?? ""
    expect(first.startsWith("event: open\ndata: {")).toBe(true)
    const grace = await writer(editing, id, GRACE)
    expect((await reader.read()).value).toContain('"type":"people"')
    const { document, editor } = JSON.parse(first.split("data: ")[1] ?? "") as Opened
    expect((await ask(editing, id, "cursor", { document, editor, cursor: "here" })).status).toBe(204)
    expect(grace.news.at(-1)).toEqual({ type: "cursor", editor, cursor: "here" })
    away.abort()
    expect(grace.news.at(-1)).toEqual({ type: "people", people: [] })
  })

  it("says what is wrong", async () => {
    const { editing, id } = await home({ "trip.md": "One\n" })
    const ada = await writer(editing, id, ADA)
    const { document, editor } = ada.opened
    for (const [rest, body, status, code] of [
      ["changes", { document: "other", editor, changes: "{}" }, 409, "not_open"],
      ["changes", { document, editor }, 400, "invalid"],
      ["changes", { document, editor, changes: "nonsense" }, 400, undefined],
      ["else", {}, 404, "not_found"],
    ] as const) {
      const answer = await ask(editing, id, rest, body)
      expect(answer.status).toBe(status)
      const { error } = (await answer.json()) as { error: { code: string } }
      if (code) expect(error.code).toBe(code)
    }
    expect((await ask(editing, "nothing", "")).status).toBe(404)
  })
})

describe("an agent that works step by step", () => {
  const TRIP = "# Trip\n\nFriday\n"

  it("is seen where it works, and makes one version of all steps", async () => {
    const { artifacts, editing, id, content } = await home({ "trip.md": TRIP })
    const ada = await writer(editing, id, ADA)
    const work = await editing.work(AGENT, id, "for Ada")
    expect(ada.news).toMatchObject([{ type: "people", people: [{ by: { agent: { name: "Helper" } }, device: "for Ada", cursor: null }] }])
    await work.replace("# Trip", "# Autumn trip")
    expect(ada.text).toBe("# Autumn trip\n\nFriday\n")
    expect(ada.news.at(-2)).toMatchObject({ type: "changed", agent: "Helper", editor: expect.any(String) })
    const cursor = ada.news.at(-1)
    expect(cursor).toMatchObject({ type: "cursor", cursor: expect.stringMatching(/^(.+)\.\1$/) })
    await ada.type("Friday", " at four")
    await work.replace("Friday at four", "Friday at five")
    await work.write(`${work.read()}\n- Tent\n`)
    const saved = await work.done()
    expect(await content()).toBe("# Autumn trip\n\nFriday at five\n\n- Tent\n")
    expect(ada.text).toBe(await content())
    expect(saved?.artifact.updatedBy).toMatchObject({ agent: { name: "Helper" }, person: { name: "Ada" } })
    expect((await artifacts.listVersions(ADA, id)).items).toHaveLength(2)
    expect(ada.news.at(-1)).toEqual({ type: "people", people: [] })
    await expect(work.replace("Tent", "Boat")).rejects.toMatchObject({ code: "not_open" })
  })

  it("keeps what people wrote since it read the file", async () => {
    const { artifacts, editing, id, content } = await home({ "trip.md": TRIP })
    const ada = await writer(editing, id, ADA)
    await ada.type("Friday", " at four")
    const work = await editing.work(AGENT, id)
    expect((await artifacts.listVersions(ADA, id)).items, "what people wrote before has its own").toHaveLength(2)
    await ada.type("four", ", sharp")
    await work.write(work.known.replace("# Trip", "# Lake"))
    expect(ada.text).toBe("# Lake\n\nFriday at four, sharp\n")
    await work.replace("# Lake", "# The lake")
    expect(work.known).toBe("# The lake\n\nFriday at four\n")
    await work.done()
    expect(await content()).toBe("# The lake\n\nFriday at four, sharp\n")
  })

  it("hears why a step didn't work, and nothing changes", async () => {
    const { editing, id } = await home({ "trip.md": "a\na\n" })
    const ada = await writer(editing, id, ADA)
    const work = await editing.work(AGENT, id)
    await expect(work.replace("b", "c")).rejects.toMatchObject({ code: "not_there" })
    await expect(work.replace("", "c")).rejects.toMatchObject({ code: "not_there" })
    await expect(work.replace("a", "c")).rejects.toMatchObject({ code: "not_clear" })
    await work.replace("a\na", "$& $1")
    expect(ada.text).toBe("$& $1\n")
    expect(await (await editing.work(AGENT, id)).done(), "nothing is new").toBeNull()
  })

  it("has no version in the middle, and what it did stays if it gives up", async () => {
    const { artifacts, editing, id, content } = await home({ "trip.md": TRIP }, { pauseMs: 0, goneMs: 0 })
    const work = await editing.work(AGENT, id)
    await work.replace("Trip", "Lake")
    await new Promise((done) => setTimeout(done, 1500))
    expect((await artifacts.listVersions(ADA, id)).items).toHaveLength(1)
    work.leave()
    await expect.poll(content, { timeout: 4000 }).toBe("# Lake\n\nFriday\n")
  })

  it("is gone after it did nothing for a long time", async () => {
    const { editing, id } = await home({ "trip.md": TRIP }, { idleMs: 0 })
    const ada = await writer(editing, id, ADA)
    const work = await editing.work(AGENT, id)
    await expect.poll(() => ada.news.at(-1), { timeout: 4000 }).toEqual({ type: "people", people: [] })
    await expect(work.write("# Lake")).rejects.toMatchObject({ code: "not_open" })
  })

  it("ends when the agent may not change the artifact any more", async () => {
    const { host, editing, id } = await home({ "trip.md": TRIP })
    const grace: Caller = { ...GRACE, actingAs: "agent", agent: { name: "Other" } }
    host.store.share(id, "grace", ["read"], ["read"])
    await expect(editing.work(grace, id)).rejects.toMatchObject({ code: "not_allowed" })
    host.store.share(id, "grace", ["read", "write"], ["read", "write"])
    const work = await editing.work(grace, id)
    host.store.share(id, "grace", ["read"], ["read"])
    await editing.checkAccess(id)
    await expect(work.replace("Trip", "Lake")).rejects.toMatchObject({ code: "not_allowed" })
  })
})
