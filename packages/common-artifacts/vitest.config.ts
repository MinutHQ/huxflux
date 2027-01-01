import { defineConfig } from "vitest/config"

export default defineConfig({
  test: {
    name: "@common-artifacts/sdk",
    environment: "node",
    pool: "forks",
    globals: false,
    include: ["src/**/*.test.ts", "hub/**/*.test.ts"],
  },
})
