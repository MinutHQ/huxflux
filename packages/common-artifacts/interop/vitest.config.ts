import { defineConfig } from "vitest/config"

export default defineConfig({
  test: {
    name: "@common-artifacts/sdk with a server",
    environment: "node",
    pool: "forks",
    globals: false,
    root: new URL(".", import.meta.url).pathname,
    include: ["**/*.test.ts"],
    testTimeout: 60_000,
    // Both files list all artifacts of the same person.
    fileParallelism: false,
  },
})
