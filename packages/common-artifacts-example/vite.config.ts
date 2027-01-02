import react from "@vitejs/plugin-react"
import { fileURLToPath } from "node:url"
import { defineConfig } from "vite"

const inWeb = (name: string) => fileURLToPath(new URL(`./web/${name}`, import.meta.url))

export default defineConfig({
  root: inWeb(""),
  plugins: [react()],
  build: {
    target: "es2022",
    // The editor is large, and comes from this computer.
    chunkSizeWarningLimit: 10_000,
    rolldownOptions: { input: [inWeb("index.html"), inWeb("embed.html")] },
  },
})
