import type { ServerUnderTest } from "../src/testing/index.ts"

function given(name: string): string {
  const value = process.env[name]
  if (!value) throw new Error(`Set ${name}. The address is what a person would enter.`)
  return value
}

/** A server that somebody else has started, only for these tests. */
export const server: ServerUnderTest = {
  address: given("ARTIFACTS_ADDRESS"),
  person: { token: given("ARTIFACTS_TOKEN"), space: given("ARTIFACTS_SPACE") },
}
