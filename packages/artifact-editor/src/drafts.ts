import type { Unsent } from "./messages.ts"

/** Where a web page keeps what couldn't be sent, such as `localStorage`. */
export type DraftStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">

const START = "artifact-editor "
const nameOf = ({ document, editor }: Unsent) => `${document} ${editor}`

/** What is kept of one artifact. Several tabs can use it at the same time. */
export class Drafts {
  /** Ends the lock that tells other tabs that this one still has its editor. */
  private release: (() => void) | null = null
  private own: string | null = null

  constructor(
    private storage: DraftStorage,
    private url: string,
  ) {}

  private all(): Record<string, Unsent> {
    try {
      return JSON.parse(this.storage.getItem(START + this.url) ?? "{}") as Record<string, Unsent>
    } catch {
      return {}
    }
  }

  private save(all: Record<string, Unsent>): void {
    try {
      if (Object.keys(all).length === 0) this.storage.removeItem(START + this.url)
      else this.storage.setItem(START + this.url, JSON.stringify(all))
    } catch {
      console.warn("What you wrote can't be kept in this browser. Leave the page open until it is saved.")
    }
  }

  /** What this tab's editor wants to have kept. */
  keep(unsent: Unsent | null): void {
    if (!unsent) return this.forgetOwn()
    const name = nameOf(unsent)
    if (this.own !== name) this.claim(name)
    this.save({ ...this.all(), [name]: unsent })
  }

  forgetOwn(): void {
    if (this.own) this.forget(this.own)
  }

  private forget(name: string): void {
    const { [name]: gone, ...rest } = this.all()
    if (gone) this.save(rest)
  }

  private claim(name: string): void {
    this.end()
    this.own = name
    // Only pages with HTTPS have locks. Without one, another tab may send the same too, which does no harm.
    const isOver = new Promise<void>((resolve) => (this.release = resolve))
    void globalThis.navigator?.locks?.request(START + name, () => isOver)
  }

  /** Gives each one that has lost its editor to `send`, and forgets it if that returns true. */
  async eachLeft(send: (unsent: Unsent) => Promise<boolean>): Promise<void> {
    for (const [name, unsent] of Object.entries(this.all())) {
      if (name === this.own) continue
      const work = async () => {
        if (await send(unsent)) this.forget(name)
      }
      const locks = globalThis.navigator?.locks
      if (locks) await locks.request(START + name, { ifAvailable: true }, (lock) => (lock ? work() : undefined))
      else await work()
    }
  }

  end(): void {
    this.release?.()
    this.release = null
  }
}
