import type { Action, Agent, Author, Person } from "../server/people.ts"
import { elsewhere } from "./address.ts"
import { ConnectionError } from "./errors.ts"

type Fields = Record<string, unknown>
const LONGEST_ID = 512
const LONGEST_TEXT = 10_000
const ACTIONS: Action[] = ["read", "use", "comment", "write"]

export const wrongAnswer = (text: string) => new ConnectionError("wrong_answer", `The server's answer is wrong. ${text}`)

/** Reads the fields of an answer. A server can send anything, so each one gets checked, and others are left out. */
export class Reader {
  readonly #fields: Fields
  readonly #server: URL
  readonly #what: string

  constructor(value: unknown, server: URL, what: string) {
    if (typeof value !== "object" || value === null || Array.isArray(value)) throw wrongAnswer(`${what} must be an object.`)
    this.#fields = value as Fields
    this.#server = server
    this.#what = what
  }

  has(name: string): boolean {
    return this.#fields[name] !== undefined && this.#fields[name] !== null
  }

  value(name: string): unknown {
    return this.#fields[name]
  }

  inner(name: string): Reader {
    return new Reader(this.#fields[name], this.#server, `${this.#what}.${name}`)
  }

  list<Item>(name: string, read: (item: Reader) => Item): Item[] {
    const items = this.#fields[name]
    if (!Array.isArray(items)) throw this.wrong(name, "must be a list")
    return items.map((item, index) => read(new Reader(item, this.#server, `${this.#what}.${name}[${index}]`)))
  }

  wrong(name: string, text: string): ConnectionError {
    return wrongAnswer(`${this.#what}.${name} ${text}.`)
  }

  text(name: string, longest = LONGEST_TEXT): string {
    const value = this.#fields[name]
    if (typeof value === "string" && value !== "" && value.length <= longest) return value
    throw this.wrong(name, "must be a text")
  }

  texts(name: string): string[] {
    const value = this.#fields[name]
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : []
  }

  id(name = "id"): string {
    const value = this.text(name, LONGEST_ID)
    if (isId(value)) return value
    throw this.wrong(name, "isn't an ID that can be used")
  }

  hash(name: string): string {
    const value = this.text(name)
    if (isHash(value)) return value
    throw this.wrong(name, "must be a SHA-256")
  }

  time(name: string): Date {
    const time = new Date(this.text(name, 100))
    if (Number.isNaN(time.getTime())) throw this.wrong(name, "must be a time")
    return time
  }

  /** Only one that's safe to open, never such as `javascript:`. */
  link(name: string): string | undefined {
    if (!this.has(name)) return undefined
    try {
      return elsewhere(this.#server, this.text(name)).href
    } catch {
      return undefined
    }
  }

  actions(name: string): Action[] {
    const names = this.texts(name)
    return ACTIONS.filter((action) => names.includes(action))
  }

  #described(): { name: string; avatar?: string } {
    const avatar = this.link("avatar")
    return { name: this.text("name"), ...(avatar !== undefined && { avatar }) }
  }

  person(): Person {
    return { id: this.id(), ...this.#described() }
  }

  #agent(): Agent {
    return {
      ...(this.has("id") && { id: this.id() }),
      ...this.#described(),
      ...(this.has("system") && { system: this.text("system") }),
    }
  }

  /** Who did something. */
  author(name: string): Author | undefined {
    if (!this.has(name)) return undefined
    const by = this.inner(name)
    if (!by.has("person") && !by.has("agent")) return undefined
    return {
      ...(by.has("person") && { person: by.inner("person").person() }),
      ...(by.has("agent") && { agent: by.inner("agent").#agent() }),
    }
  }
}

export const isHash = (text: string): boolean => /^[0-9a-f]{64}$/.test(text)

/** An ID becomes a part of an address, where these two would lead somewhere else. */
export const isId = (text: string): boolean =>
  text !== "" && text.length <= LONGEST_ID && ![".", ".."].includes(text) && !/[\p{Cc}\p{Cs}]/u.test(text)
