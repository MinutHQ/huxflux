import react from "@vitejs/plugin-react"
import { fileURLToPath } from "node:url"
import { defineConfig } from "vite"

const inWeb = (name: string) => fileURLToPath(new URL(`./web/${name}`, import.meta.url))

export default defineConfig({
  root: inWeb(""),
  plugins: [react()],
  // Its WebAssembly is part of the script, so that nothing has to be set up for it.
  resolve: { alias: { "loro-crdt": "loro-crdt/base64" } },
  build: {
    target: "es2022",
    // The editor is large, and comes from this computer.
    chunkSizeWarningLimit: 10_000,
    rolldownOptions: { input: [inWeb("index.html"), inWeb("embed.html")] },
  },
})
