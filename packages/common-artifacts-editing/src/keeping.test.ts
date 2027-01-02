import { createArtifacts, type Caller } from "@common-artifacts/sdk/server"
import { afterEach, describe, expect, it } from "vitest"

import { ADA, GRACE, home, writer, Writer } from "./editing.fixture.ts"
import { Editing, type EditingOptions } from "./editing.ts"
import { MemoryDocuments } from "./keeping.ts"
import { documentStoreTests } from "./testing.ts"

const TEXT = { "trip.md": "# Trip\n\nFriday\n" }

/** One that fails when it is told to, like a database that is away for a moment. */
class Shaky extends MemoryDocuments {
  isDown = false

  override async append(artifact: string, entries: Uint8Array[]) {
    if (this.isDown) throw new Error("The database is away.")
    await super.append(artifact, entries)
  }
}

const open: Editing[] = []
afterEach(async () => void (await Promise.all(open.splice(0).map((one) => one.close()))))

/** What a new process has: the same artifacts and the same store, and nothing else. */
function next(options: EditingOptions) {
  const editing = new Editing(options)
  open.push(editing)
  return editing
}

/** As it is on the disk right now, because the process that is gone goes on here. */
async function diskOf(documents: MemoryDocuments, artifact: string) {
  const disk = new MemoryDocuments()
  const [first, ...rest] = await documents.load(artifact)
  if (first) await disk.replace(artifact, first)
  await disk.append(artifact, rest)
  return disk
}

describe("a store in memory", () => {
  for (const { name, run } of documentStoreTests(async () => new MemoryDocuments())) it(name, run)
})

describe("after the process has crashed", () => {
  it("makes a version of what people wrote, by whoever did", async () => {
    const documents = new MemoryDocuments()
    const { artifacts, editing, id, content } = await home(TEXT, {}, documents)
    await (await writer(editing, id, ADA)).type("Friday", " at four")
    await (await writer(editing, id, GRACE)).type("# Trip", " to the lake")
    const again = next({ artifacts, documents: await diskOf(documents, id) })
    await again.resume()
    await again.save(id)
    expect(await content()).toBe("# Trip to the lake\n\nFriday at four\n")
    expect((await artifacts.get(ADA, id)).updatedBy.person?.name).toBe("Grace")
  })

  it("lets an editor go on in the same document, with what it couldn't send", async () => {
    const documents = new MemoryDocuments()
    const { artifacts, editing, id } = await home(TEXT, {}, documents)
    const ada = await writer(editing, id, ADA)
    await ada.type("Friday", " at four")
    const unsent = ada.write("# Trip", " to the lake")
    const again = next({ artifacts, documents: await diskOf(documents, id) })
    const { document, editor } = ada.opened
    const back = new Writer(again, id, ADA)
    await back.open({ document, editor, has: ada.doc.oplogVersion().encode() })
    expect(back.opened).toMatchObject({ document, editor })
    await again.change(ADA, back.seat, unsent)
    expect((await writer(again, id, GRACE)).text).toBe("# Trip to the lake\n\nFriday at four\n")
  })

  it("never gives somebody the place of another person", async () => {
    const documents = new MemoryDocuments()
    const { artifacts, editing, id } = await home(TEXT, {}, documents)
    const { document, editor } = (await writer(editing, id, ADA)).opened
    const grace = new Writer(next({ artifacts, documents: await diskOf(documents, id) }), id, GRACE)
    await grace.open({ document, editor })
    expect(grace.opened.document).toBe(document)
    expect(grace.opened.editor).not.toBe(editor)
  })

  it("puts in a version that somebody published meanwhile", async () => {
    const documents = new MemoryDocuments()
    const { artifacts, editing, id, first, content } = await home(TEXT, {}, documents)
    await (await writer(editing, id, ADA)).type("Friday", " at four")
    const files = [{ path: "trip.md", content: "# Our trip\n\nFriday\n" }]
    await artifacts.publish(GRACE, { artifact: id, basedOn: first, title: "Trip", text: "A trip", files })
    const again = next({ artifacts, documents: await diskOf(documents, id) })
    await again.resume()
    await again.save(id)
    expect(await content()).toBe("# Our trip\n\nFriday at four\n")
  })

  it("asks the host for the context of whoever wrote", async () => {
    const documents = new MemoryDocuments()
    const { host, artifacts, editing, id } = await home(TEXT, {}, documents)
    const ada: Caller = { ...ADA, context: { secret: "customer-7" } }
    await (await writer(editing, id, ada)).type("Friday", " at four")
    const disk = await diskOf(documents, id)
    const words = (await disk.load(id)).map((entry) => Buffer.from(entry).toString("latin1")).join()
    expect(words).toContain("Ada")
    expect(words).not.toContain("customer-7")
    const seen: unknown[] = []
    const watched = createArtifacts({ ...host, store: new Proxy(host.store, {
      get: (store, name) => {
        const value = Reflect.get(store, name) as unknown
        if (typeof value !== "function") return value
        return (...given: unknown[]) => {
          if (name === "getArtifact") seen.push((given[0] as Caller).context)
          return (value as (...all: unknown[]) => unknown).apply(store, given)
        }
      },
    }) })
    const again = next({ artifacts: watched, documents: disk, callerOf: (who) => ({ ...who, context: `of ${who.person.id}` }) as Caller })
    await again.resume()
    await again.save(id)
    expect(seen.length).toBeGreaterThan(0)
    expect(new Set(seen)).toEqual(new Set(["of ada"]))
    expect((await artifacts.get(ADA, id)).updatedBy.person?.name).toBe("Ada")
  })

  it("forgets what belongs to an artifact that is gone", async () => {
    const documents = new MemoryDocuments()
    const { artifacts, editing, id } = await home(TEXT, {}, documents)
    await (await writer(editing, id, ADA)).type("Friday", " at four")
    const disk = await diskOf(documents, id)
    await artifacts.deleteArtifact(ADA, id)
    await next({ artifacts, documents: disk }).resume()
    expect(await disk.list()).toEqual([])
  })
})

describe("while the store is away", () => {
  it("accepts nothing, tells nobody, and takes the same again later", async () => {
    const documents = new Shaky()
    const { editing, id } = await home(TEXT, {}, documents)
    const [ada, grace] = [await writer(editing, id, ADA), await writer(editing, id, GRACE)]
    const changes = ada.write("Friday", " at four")
    documents.isDown = true
    await expect(editing.change(ADA, ada.seat, changes)).rejects.toThrow("away")
    expect(grace.text).toBe("# Trip\n\nFriday\n")
    await expect(editing.change(ADA, ada.seat, changes)).rejects.toThrow("away")
    documents.isDown = false
    await editing.change(ADA, ada.seat, changes)
    expect(grace.text).toBe("# Trip\n\nFriday at four\n")
  })
})

describe("what is kept", () => {
  it("is small again after each version", async () => {
    const documents = new MemoryDocuments()
    const { editing, id } = await home(TEXT, {}, documents)
    const ada = await writer(editing, id, ADA)
    for (const word of ["a", "b", "c"]) await ada.type("Friday", word)
    expect((await documents.load(id)).length).toBeGreaterThan(3)
    await editing.save(id)
    expect(await documents.load(id)).toHaveLength(1)
  })

  it("is removed when nobody has used the document for a while", async () => {
    const documents = new MemoryDocuments()
    const { editing, id } = await home(TEXT, { goneMs: 0, keptMs: 100 }, documents)
    const ada = new Writer(editing, id, ADA)
    const leave = await ada.open()
    await ada.type("Friday", " at four")
    leave()
    await expect.poll(() => documents.list(), { timeout: 5000 }).toEqual([])
  })
})
