import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import path from 'path'
import { readFileSync } from 'fs'

const webRoot = path.resolve(__dirname, '../web')

// The release workflow writes the release version into tauri.conf.json before
// building, so it is the version of this bundle.
const appVersion: string = JSON.parse(readFileSync(path.resolve(__dirname, 'src-tauri/tauri.conf.json'), 'utf8')).version

// The desktop app has no JS source of its own — it uses apps/web as its
// frontend. This config points Vite at the web app's root so that
// `tauri dev` and `tauri build` serve/build the same source as the web app.
export default defineConfig({
  root: webRoot,
  plugins: [react(), tailwindcss()],
  define: {
    'import.meta.env.VITE_HUXFLUX_VERSION': JSON.stringify(appVersion),
  },
  resolve: {
    alias: {
      "@": path.resolve(webRoot, 'src'),
    },
    dedupe: ["react", "react-dom", "@tanstack/react-query", "@tanstack/react-router"],
  },
  server: {
    port: 1420,
    strictPort: true,
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    // Output to apps/desktop/dist so tauri.conf.json's frontendDist: "../dist" resolves correctly
    outDir: path.resolve(__dirname, 'dist'),
    emptyOutDir: true,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes("@tabler/icons-react")) return "icons"
          if (id.includes("@xterm/")) return "xterm"
          if (id.includes("@tauri-apps/")) return "tauri"
          if (id.includes("@tanstack/")) return "query"
          if (id.includes("node_modules/react") || id.includes("node_modules/react-dom")) return "react"
        },
      },
    },
  },
})
