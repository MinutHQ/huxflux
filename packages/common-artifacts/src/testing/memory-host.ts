import type { HttpHost, SignIn } from "../server/host.ts"
import type { MemorySpace } from "./memory-access.ts"
import { MemoryFiles } from "./memory-files.ts"
import { MemoryStore } from "./memory-store.ts"

export interface MemoryHostOptions<Context> extends Partial<Omit<HttpHost<Context>, "store" | "files" | "comments" | "data">> {
  spaces: MemorySpace[]
  /** Who signs in with which token. */
  tokens?: Record<string, SignIn<Context>>
}

/** A whole home in memory, for your tests. Nothing in it is a secret, so never use it for anything else. */
export function memoryHost<Context = unknown>({ spaces, tokens = {}, ...options }: MemoryHostOptions<Context>) {
  const store = new MemoryStore(spaces)
  const host: HttpHost<Context> & { store: MemoryStore; files: MemoryFiles } = {
    store,
    comments: store,
    data: store,
    files: new MemoryFiles(),
    limits: { fileBytes: 50 << 20, versionBytes: 50 << 20, files: 500, manifestBytes: 1 << 20 },
    idSecret: "only-for-tests-only-for-tests-only",
    name: "Memory",
    api: "https://memory.example/common-artifacts/v1",
    auth: { token: true },
    offers: { push: true, public: true, comments: true, data: true },
    urlOf: ({ id }) => `https://memory.example/a/${id}`,
    authenticate: async (request) => {
      const token = request.headers.get("authorization")?.replace(/^Bearer /i, "") ?? ""
      return Object.hasOwn(tokens, token) ? (tokens[token] ?? null) : null
    },
    ...options,
  }
  return host
}
