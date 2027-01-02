import type { Caller, Saved } from "@common-artifacts/sdk/server"

import { EditingError, notOpen, type News } from "./messages.ts"
import type { Room } from "./room.ts"

/** What a piece of work needs from the editing around it. */
export interface WorkDesk<Context> {
  room: Room<Context>
  editor: string
  /** Waits until the last step is kept, and others have heard of it. */
  written(): Promise<void>
  /** Asks whether the agent may still change the artifact. */
  check(): Promise<void>
  /** Makes one version of everything until now, by the agent. */
  save(): Promise<Saved | null>
}

/**
 * An agent that changes an artifact step by step. Everybody sees each step at once, and the agent's name where it
 * works. All steps together become one version, with what people wrote meanwhile. People can't undo them by accident:
 * their own undo only takes back what they did.
 */
export class Work<Context = unknown> {
  readonly #caller: Caller<Context>
  readonly #desk: WorkDesk<Context>
  #ended: EditingError | null = null
  /** What the agent knows of the file. People may have written more since. */
  #known: string

  constructor(caller: Caller<Context>, desk: WorkDesk<Context>) {
    this.#caller = caller
    this.#desk = desk
    this.#known = desk.room.written()
  }

  /** What the agent read last, with its own changes. */
  get known(): string {
    return this.#known
  }

  /** The file as it is now, with what people wrote. */
  read(): string {
    this.#check()
    return (this.#known = this.#desk.room.written())
  }

  /** Puts `next` where `old` is. That has to be in the file exactly once, so give enough of what is around it. */
  async replace(old: string, next: string): Promise<void> {
    await this.#step((now) => {
      const places = old === "" ? 0 : now.split(old).length - 1
      if (places === 0) throw new EditingError("not_there", "This text isn't in the file. Somebody may have changed it, so read it again.")
      if (places > 1) throw new EditingError("not_clear", `This text is in the file ${places} times. Give more of what is around it.`)
      return { base: now, next: now.replace(old, () => next) }
    })
    // If the agent never read this place, it still doesn't know what people wrote there.
    if (this.#known.split(old).length === 2) this.#known = this.#known.replace(old, () => next)
  }

  /** The whole file, as the agent wants it. What people wrote since the agent read it stays. */
  async write(next: string): Promise<void> {
    await this.#step(() => ({ base: this.#known, next }))
    this.#known = next
  }

  /** Ends the work with one version. `null` if nothing is different. */
  async done(): Promise<Saved | null> {
    this.#check()
    await this.#desk.check()
    const saved = await this.#desk.save()
    this.leave()
    return saved
  }

  /** Ends it without a version of its own, such as after a failure. What was done stays, and is saved like what people write. */
  leave(): void {
    this.#desk.room.end(this.#desk.editor, null, Date.now())
    this.#ended ??= notOpen()
  }

  /** Called by the room, such as when the agent may not change the artifact any more. */
  hear(news: News): void {
    if (news.type === "closed") this.#ended = new EditingError(news.code, news.message)
  }

  #check(): void {
    if (this.#ended) throw this.#ended
  }

  async #step(change: (now: string) => { base: string; next: string }): Promise<void> {
    this.#check()
    await this.#desk.check()
    this.#check()
    this.#desk.room.step(this.#caller, this.#desk.editor, change, Date.now())
    await this.#desk.written()
  }
}
