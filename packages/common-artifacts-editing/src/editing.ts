import { ArtifactError, type Artifacts, type Caller, type Publication, type Saved } from "@common-artifacts/sdk/server"

import { MOST_OPEN, TIMING, type Timing } from "./limits.ts"
import { loadMerging } from "./merging.ts"
import { EditingError, notOpen, type News, type Opened, type Opening } from "./messages.ts"
import { Room } from "./room.ts"
import { checkWrite, readText, sourceOf, withSource } from "./versions.ts"
import { Work } from "./work.ts"

export interface EditingOptions<Context = unknown> {
  artifacts: Artifacts<Context>
  timing?: Partial<Timing>
  /** What went wrong while nobody waited for an answer, such as a version that couldn't be saved yet. */
  onError?(error: unknown): void
}

export interface Seat {
  artifact: string
  document: string
  editor: string
}

/** Everything that waits for the same artifact goes one after the other. */
interface Place<Context> {
  room: Room<Context>
  last: Promise<unknown>
}

const TICK_MS = 1000
const CHECK_MS = 30_000

/**
 * Lets people and agents change the same artifact at the same time. Documents are in memory, so all editors of an
 * artifact have to reach the same process.
 */
export class Editing<Context = unknown> {
  readonly #artifacts: Artifacts<Context>
  readonly #timing: Timing
  readonly #onError: (error: unknown) => void
  readonly #places = new Map<string, Promise<Place<Context>>>()
  #timer: ReturnType<typeof setInterval> | undefined
  #checkedAt = Date.now()

  constructor({ artifacts, timing, onError }: EditingOptions<Context>) {
    this.#artifacts = artifacts
    this.#timing = { ...TIMING, ...timing }
    this.#onError = onError ?? ((error) => console.error(error))
  }

  /** What others do from now on goes to `hear`, until `leave` or `closed`. */
  async open(
    caller: Caller<Context>, artifact: string, opening: Opening, device: string, hear: (news: News) => void,
  ): Promise<{ opened: Opened; leave: () => void }> {
    await checkWrite(this.#artifacts, caller, artifact)
    await this.#within(caller, artifact, (room) => this.#pull(room, caller, artifact))
    const { room } = await this.#place(caller, artifact)
    const opened = room.enter(caller, opening, device, hear, Date.now())
    return { opened, leave: () => room.end(opened.editor, null, Date.now(), hear) }
  }

  /** Takes what an editor did, as Loro's JSON updates. Sending the same again is safe. */
  async change(caller: Caller<Context>, seat: Seat, changes: string): Promise<void> {
    await checkWrite(this.#artifacts, caller, seat.artifact)
    const room = await this.#known(seat)
    room.receive(caller, seat.editor, changes, Date.now())
  }

  /** Passes on where an editor is. Nobody looks at it here, and it is never saved. */
  async point(caller: Caller<Context>, seat: Seat, cursor: string | null): Promise<void> {
    const room = await this.#known(seat)
    room.point(caller, seat.editor, cursor, Date.now())
  }

  /**
   * Publishes a version of somebody who worked on an earlier one, such as an agent. What people wrote since then stays,
   * and they see the changes at once.
   */
  async publish(caller: Caller<Context>, publication: Publication & { artifact: string; basedOn: string }): Promise<Saved> {
    const { artifact, basedOn } = publication
    await checkWrite(this.#artifacts, caller, artifact)
    const wanted = await sourceOf(publication)
    if (!wanted) return this.#artifacts.publish(caller, publication)
    return this.#within(caller, artifact, async (room) => {
      // First what people wrote, as a version of their own.
      await this.#save(room, artifact)
      await this.#pull(room, caller, artifact)
      const base = basedOn === room.base.version ? room.base : await readText(this.#artifacts, caller, artifact, basedOn)
      room.merge(base.source, wanted.source, caller, Date.now())
      const files = publication.files.map((file) => (file === wanted.file ? { ...wanted.file, content: room.written() } : file))
      const seen = room.changed
      const saved = await this.#artifacts.publish(caller, { ...publication, files, basedOn: room.base.version })
      room.saved(await readText(this.#artifacts, caller, artifact, saved.artifact.current), seen)
      return saved
    })
  }

  /**
   * Lets an agent change the artifact step by step, while people watch and go on writing. End it with `done` or
   * `leave`, also after a failure. `device` is shown next to the agent's name, such as "for Ada".
   */
  async work(caller: Caller<Context>, artifact: string, device = ""): Promise<Work<Context>> {
    // First what people wrote, as a version of their own.
    await this.save(artifact)
    let hear: (news: News) => void = () => undefined
    const { opened } = await this.open(caller, artifact, {}, device, (news) => hear(news))
    const room = await this.#known({ artifact, ...opened })
    room.works(opened.editor, Date.now())
    const work = new Work<Context>(caller, {
      room,
      editor: opened.editor,
      check: async () => void (await checkWrite(this.#artifacts, caller, artifact)),
      save: () => this.#within(caller, artifact, () => this.#save(room, artifact, caller)),
    })
    hear = (news) => work.hear(news)
    return work
  }

  /** After a version was published in another way, so that people who edit get it now. */
  async published(caller: Caller<Context>, artifact: string): Promise<void> {
    if (this.#places.has(artifact)) await this.#within(caller, artifact, (room) => this.#pull(room, caller, artifact))
  }

  /** Makes a version of what people wrote, without waiting for a pause. */
  async save(artifact: string): Promise<void> {
    const place = await this.#places.get(artifact)
    if (place) await this.#after(place, () => this.#save(place.room, artifact))
  }

  /** Saves everything. Call it before your server stops. */
  async close(): Promise<void> {
    clearInterval(this.#timer)
    const news: News = { type: "closed", code: "internal", message: "The server starts again.", again: true }
    for (const [artifact, opening] of [...this.#places]) {
      const { room } = await opening
      await this.save(artifact).catch(this.#onError)
      room.close(news, Date.now())
      this.#places.delete(artifact)
    }
  }

  async #known({ artifact, document }: Seat): Promise<Room<Context>> {
    const place = await this.#places.get(artifact)
    if (place?.room.id !== document) throw notOpen()
    return place.room
  }

  #place(caller: Caller<Context>, artifact: string): Promise<Place<Context>> {
    const known = this.#places.get(artifact)
    if (known) return known
    if (this.#places.size >= MOST_OPEN) throw new EditingError("too_many_documents", "Too many documents are open.", 429)
    const opening = this.#begin(caller, artifact)
    this.#places.set(artifact, opening)
    opening.catch(() => this.#places.delete(artifact))
    this.#timer ??= setInterval(() => void this.#tick().catch(this.#onError), TICK_MS)
    this.#timer.unref()
    return opening
  }

  async #begin(caller: Caller<Context>, artifact: string): Promise<Place<Context>> {
    await loadMerging()
    const { current } = await this.#artifacts.get(caller, artifact)
    const base = await readText(this.#artifacts, caller, artifact, current)
    return { room: new Room<Context>(base, Date.now()), last: Promise.resolve() }
  }

  async #within<T>(caller: Caller<Context>, artifact: string, work: (room: Room<Context>) => Promise<T>): Promise<T> {
    const place = await this.#place(caller, artifact)
    return this.#after(place, () => work(place.room))
  }

  #after<T>(place: Place<Context>, work: () => Promise<T>): Promise<T> {
    const done = place.last.then(work)
    place.last = done.catch(() => undefined)
    return done
  }

  /** Puts in the newest version, if it isn't in the document yet. */
  async #pull(room: Room<Context>, caller: Caller<Context>, artifact: string): Promise<void> {
    const { current } = await this.#artifacts.get(caller, artifact)
    if (current === room.base.version) return
    const next = await readText(this.#artifacts, caller, artifact, current)
    const before = room.changed
    room.merge(room.base.source, next.source, caller, Date.now())
    room.saved(next, null)
    room.writer ??= caller
    const now = Date.now()
    room.changed = room.written() === next.source ? null : (before ?? { since: now, last: now })
  }

  async #save(room: Room<Context>, artifact: string, writer = room.writer): Promise<Saved | null> {
    if (!room.changed || !writer) return null
    for (let tries = 0; ; tries += 1) {
      const [seen, source] = [room.changed, room.written()]
      if (source === room.base.source) {
        room.changed = null
        return null
      }
      try {
        const saved = await this.#artifacts.publish(writer, withSource(artifact, room.base, source))
        room.saved(await readText(this.#artifacts, writer, artifact, saved.artifact.current), seen)
        return saved
      } catch (error) {
        if (!(error instanceof ArtifactError) || error.code !== "conflict" || tries === 4) throw error
        await this.#pull(room, writer, artifact)
      }
    }
  }

  async #tick(): Promise<void> {
    const now = Date.now()
    const checks = now - this.#checkedAt >= CHECK_MS
    if (checks) this.#checkedAt = now
    for (const [artifact, opening] of [...this.#places]) {
      const { room } = await opening.catch(() => ({ room: null }))
      if (!room) continue
      if (checks) await this.checkAccess(artifact)
      room.endIdle(this.#timing.idleMs, now)
      if (room.isDue(this.#timing, now)) {
        await this.save(artifact).catch((error: unknown) => {
          room.notBefore = Date.now() + 30_000
          this.#onError(error)
        })
      }
      if (room.people.length > 0 || room.changed || now - room.usedAt < this.#timing.keptMs) continue
      this.#places.delete(artifact)
      room.free()
    }
  }

  /** Ends the connections of everybody who may not change this artifact any more. Call it when you take away access. */
  async checkAccess(artifact: string): Promise<void> {
    const place = await this.#places.get(artifact)
    for (const { caller, shown } of place?.room.people ?? []) {
      try {
        await checkWrite(this.#artifacts, caller, artifact)
      } catch (error) {
        if (!(error instanceof ArtifactError)) throw error
        place?.room.end(shown.editor, { type: "closed", code: error.code, message: error.message, again: false }, Date.now())
      }
    }
  }
}

export const createEditing = <Context = unknown>(options: EditingOptions<Context>) => new Editing<Context>(options)
