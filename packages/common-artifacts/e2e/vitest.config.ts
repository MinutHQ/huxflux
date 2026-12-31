import { defineConfig } from "vitest/config"

export default defineConfig({
  test: {
    name: "@common-artifacts/sdk in a browser",
    environment: "node",
    pool: "forks",
    globals: false,
    root: new URL(".", import.meta.url).pathname,
    include: ["**/*.test.ts"],
    testTimeout: 60_000,
    hookTimeout: 120_000,
  },
})
