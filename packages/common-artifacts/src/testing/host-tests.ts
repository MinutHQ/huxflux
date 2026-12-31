import { commentRaces, comments } from "./host-comments.ts"
import { storage } from "./host-files.ts"
import { Kit, type HostUnderTest } from "./host-kit.ts"
import { races } from "./host-races.ts"
import { recordRaces, records } from "./host-records.ts"
import { deleting, files, lists, publishing } from "./host-rules.ts"

export interface HostTest {
  name: string
  /** Why this one can't tell anything about your host. */
  skip?: string
  /** Fails with an error that says what is wrong. */
  run(): Promise<void>
}

export interface HostTestOptions {
  /** Your database does one transaction at a time. Then there are no races, and a test would only seem to pass. */
  oneAtATime?: boolean
  /** You have comments, so test them too. */
  comments?: boolean
  /** Your pages can save data, so test that too. */
  data?: boolean
}

/**
 * Tests for your own store and file storage, for any test runner. `open` is called for each test, and has to return a
 * host with an empty database.
 */
export function hostTests<Context = unknown>(
  open: () => Promise<HostUnderTest<Context>>,
  { oneAtATime = false, comments: hasComments = false, data: hasData = false }: HostTestOptions = {},
): HostTest[] {
  const inOrder = Object.entries({ ...publishing, ...deleting, ...files, ...lists, ...(hasComments && comments), ...(hasData && records) })
  const atOnce = Object.entries({ ...races, ...(hasComments && commentRaces), ...(hasData && recordRaces) })
  const reason = "This database does one transaction at a time."
  return [
    ...inOrder.map(([name, rule]) => ({ name, run: async () => rule(await Kit.of(await open())) })),
    ...atOnce.map(([name, race]) => ({
      name,
      ...(oneAtATime && { skip: reason }),
      run: async () => race(await Kit.of(await open())),
    })),
    ...Object.entries(storage).map(([name, test]) => ({ name, run: async () => test((await open()).files) })),
  ]
}
