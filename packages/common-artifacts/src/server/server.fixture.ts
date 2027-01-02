import type { ArtifactError } from "../errors.ts"
import { memoryHost, type MemoryHostOptions } from "../testing/index.ts"
import type { Action, Caller } from "./index.ts"

export const DAY = 86_400_000
export const all: Action[] = ["read", "use", "comment", "write"]
export const spaces = [
  { id: "team", name: "Team", fileScope: "acme", members: ["u-ada@acme.example", "u-kim"] },
  { id: "private", name: "Private", fileScope: "acme", members: ["u-ada@acme.example"] },
]
export const adaHerself = { id: "u-ada@acme.example", name: "Ada" }
export const kimHerself = { id: "u-kim", name: "Kim" }
export const ada: Caller = { person: adaHerself, actingAs: "person" }
export const kim: Caller = { person: kimHerself, actingAs: "person" }
export const agentOf = ({ person }: Caller): Caller => ({ person, actingAs: "agent", agent: { id: "own-7", name: "Helper" } })
export const page = { title: "Sales", text: "Sales per region.", files: [{ path: "index.html", content: "<p>1" }] }

export function newHost(options: Partial<MemoryHostOptions<unknown>> = {}) {
  const clock = { now: new Date("2027-01-04T09:30:00Z") }
  const errors: unknown[] = []
  const host = memoryHost({ spaces, now: () => clock.now, onError: (error) => errors.push(error), ...options })
  return { host, clock, errors }
}

export const refusal = (attempt: Promise<unknown>): Promise<string> =>
  attempt.then(() => "nothing was refused", (error: ArtifactError) => error.code ?? String(error))
