import { defineConfig } from "vitest/config"

export default defineConfig({
  test: {
    name: "relay-client",
    environment: "node",
    pool: "forks",
    globals: false,
    include: ["src/**/*.test.ts"],
  },
})
