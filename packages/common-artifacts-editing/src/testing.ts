import type { DocumentStore } from "./keeping.ts"

export interface StoreTest {
  name: string
  run(): Promise<void>
}

const bytes = (...numbers: number[]) => new Uint8Array(numbers)

function same(found: unknown, wanted: unknown, what: string): void {
  const [one, other] = [found, wanted].map((value) => JSON.stringify(value))
  if (one !== other) throw new Error(`${what}: expected ${other}, found ${one}`)
}

const shown = async (store: DocumentStore, artifact: string) => (await store.load(artifact)).map((entry) => [...entry])

const TESTS: Record<string, (store: DocumentStore) => Promise<void>> = {
  "has nothing of an artifact that it doesn't know": async (store) => {
    same(await shown(store, "one"), [], "load")
    same(await store.list(), [], "list")
    await store.remove("one")
  },
  "gives entries back in order, with every byte as it was": async (store) => {
    await store.replace("one", bytes(0, 255, 128))
    await store.append("one", [bytes(1), bytes(), bytes(2)])
    await store.append("one", [bytes(3)])
    same(await shown(store, "one"), [[0, 255, 128], [1], [], [2], [3]], "load")
  },
  "replaces everything of one artifact, and nothing of others": async (store) => {
    await store.replace("one", bytes(1))
    await store.append("one", [bytes(2)])
    await store.replace("two", bytes(7))
    await store.replace("one", bytes(3))
    await store.append("one", [bytes(4)])
    same(await shown(store, "one"), [[3], [4]], "load")
    same(await shown(store, "two"), [[7]], "load of the other")
    same((await store.list()).sort(), ["one", "two"], "list")
  },
  "removes everything of one artifact": async (store) => {
    await store.replace("one", bytes(1))
    await store.append("one", [bytes(2)])
    await store.replace("two", bytes(7))
    await store.remove("one")
    same(await shown(store, "one"), [], "load")
    same(await store.list(), ["two"], "list")
  },
  "keeps the order with many entries": async (store) => {
    await store.replace("one", bytes(0))
    for (let at = 1; at <= 30; at += 1) await store.append("one", [bytes(at, 0), bytes(at, 1)])
    const wanted = Array.from({ length: 30 }, (_, at) => [[at + 1, 0], [at + 1, 1]]).flat()
    same(await shown(store, "one"), [[0], ...wanted], "load")
  },
  "takes a large document": async (store) => {
    const large = new Uint8Array(5 << 20).fill(7)
    await store.replace("one", large)
    const [found] = await store.load("one")
    same([found?.length, found?.at(-1)], [large.length, 7], "length and last byte")
  },
}

/** Tests for your own store of live documents, for any test runner. `open` has to return an empty one each time. */
export const documentStoreTests = (open: () => Promise<DocumentStore>): StoreTest[] =>
  Object.entries(TESTS).map(([name, test]) => ({ name, run: async () => test(await open()) }))
