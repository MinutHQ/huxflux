import type { HostTest } from "./host-tests.ts"
import { agents, anyone, people } from "./server-access.ts"
import { Answer, type Description } from "./server-answers.ts"
import { comments } from "./server-comments.ts"
import { ServerKit, type ServerUnderTest } from "./server-kit.ts"
import { deleting, pushing } from "./server-pushing.ts"
import { races } from "./server-races.ts"
import { records } from "./server-records.ts"
import { connecting, reading } from "./server-reading.ts"
import { NEEDS, type Need } from "./server-rules.ts"

async function describe({ address, fetch: ask = fetch }: ServerUnderTest): Promise<Description> {
  const place = new URL("/.well-known/common-artifacts", address)
  const answer = await Answer.of(await ask(new Request(place, { redirect: "manual" })))
  const description = answer.is(200, place.href).json<Description>()
  if (typeof description.api !== "string") throw new Error(`${place.href}: api is missing`)
  return { ...description, features: description.features ?? [], auth: description.auth ?? [] }
}

/**
 * Tests for any server, over HTTP, in any language and for any test runner. First it asks the server what it offers.
 * A test has `skip` if the server doesn't offer something, or if you haven't given what the test needs.
 */
export async function serverTests(server: ServerUnderTest): Promise<HostTest[]> {
  const description = await describe(server)
  const has: Record<Need, boolean> = {
    push: description.features.includes("push"),
    public: description.features.includes("public"),
    comments: description.features.includes("comments"),
    data: description.features.includes("data"),
    oauth: description.auth.includes("oauth"),
    someoneElse: server.someoneElse !== undefined,
    share: server.share !== undefined,
    makePublic: server.makePublic !== undefined,
  }
  const rules = { ...connecting, ...reading, ...pushing, ...deleting, ...people, ...agents, ...anyone, ...comments, ...records, ...races }
  return Object.entries(rules).map(([name, { needs = [], run }]) => {
    const missing = needs.find((need) => !has[need])
    return {
      name,
      ...(missing && { skip: NEEDS[missing] }),
      run: async () => {
        const kit = new ServerKit(server, description)
        try {
          await run(kit)
        } finally {
          await kit.clean()
        }
      },
    }
  })
}
