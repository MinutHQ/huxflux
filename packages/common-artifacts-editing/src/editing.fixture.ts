import { createArtifacts, type Caller } from "@common-artifacts/sdk/server"
import { memoryHost } from "@common-artifacts/sdk/testing"
import { LoroDoc, type JsonSchema, type PeerID } from "loro-crdt/base64"
import { afterEach } from "vitest"

import { Editing } from "./editing.ts"
import type { DocumentStore } from "./keeping.ts"
import type { News, Opened } from "./messages.ts"

export const person = (name: string): Caller => ({ actingAs: "person", person: { id: name.toLowerCase(), name } })
export const ADA = person("Ada")
export const GRACE = person("Grace")
export const AGENT: Caller = { ...ADA, actingAs: "agent", agent: { name: "Helper" } }
export const PAGE = "<!doctype html><title>Trip</title><h1>Trip</h1><p>We leave on Friday.</p><p>Bring a tent.</p>"
const places: Editing[] = []
afterEach(async () => void (await Promise.all(places.splice(0).map((one) => one.close()))))

export async function home(files: Record<string, string>, timing = {}, documents?: DocumentStore) {
  const host = memoryHost({ spaces: [{ id: "team", name: "Team", fileScope: "team", members: ["ada", "grace"] }] })
  const artifacts = createArtifacts(host)
  const packed = Object.entries(files).map(([path, content]) => ({ path, content }))
  const { artifact } = await artifacts.publish(ADA, { space: "team", title: "Trip", text: "A trip", files: packed })
  host.store.share(artifact.id, "grace", ["read", "write"])
  const editing = new Editing({ artifacts, timing, ...(documents && { documents }) })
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
export class Writer {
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

export async function writer(editing: Editing, id: string, caller: Caller) {
  const one = new Writer(editing, id, caller)
  await one.open()
  return one
}
