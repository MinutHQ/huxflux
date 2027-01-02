import react from "@vitejs/plugin-react"
import { fileURLToPath } from "node:url"
import { defineConfig } from "vite"

export default defineConfig({
  root: fileURLToPath(new URL("./web", import.meta.url)),
  plugins: [react()],
  // Its WebAssembly is part of the script, so that nothing has to be set up for it.
  resolve: { alias: { "loro-crdt": "loro-crdt/base64" } },
  build: { target: "es2022" },
})
