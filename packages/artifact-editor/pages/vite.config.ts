import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { defineConfig, type Plugin } from "vite"

const root = fileURLToPath(new URL(".", import.meta.url))

/** Puts scripts and styles into the page, so that one file is everything and opens from a disk. */
function oneFile(): Plugin {
  return {
    name: "one-file",
    enforce: "post",
    generateBundle(_options, bundle) {
      for (const page of Object.values(bundle)) {
        if (page.type !== "asset" || !page.fileName.endsWith(".html")) continue
        page.source = String(page.source)
          .replace(/<script[^>]*src="[^"]*?([^"/]+\.js)"[^>]*><\/script>/g, (_tag, name: string) => {
            const script = Object.values(bundle).find((one) => one.type === "chunk" && one.fileName.endsWith(name))
            return script?.type === "chunk" ? `<script type="module">${script.code.replaceAll("</script", "<\\/script")}</script>` : ""
          })
          .replace(/<link[^>]*rel="stylesheet"[^>]*href="[^"]*?([^"/]+\.css)"[^>]*>/g, (_tag, name: string) => {
            const style = Object.values(bundle).find((one) => one.type === "asset" && one.fileName.endsWith(name))
            return style?.type === "asset" ? `<style>${String(style.source)}</style>` : ""
          })
      }
      for (const [name, one] of Object.entries(bundle)) if (!one.fileName.endsWith(".html")) delete bundle[name]
    },
  }
}

export default defineConfig({
  root,
  plugins: [oneFile()],
  // Apps load the WebAssembly as a file of its own. Here it is part of the script.
  resolve: { alias: { "loro-crdt": "loro-crdt/base64" } },
  build: {
    outDir: join(root, "../dist"),
    emptyOutDir: true,
    target: "es2022",
    modulePreload: false,
    rolldownOptions: { input: join(root, process.env.PAGE ?? "try-markdown.html") },
  },
})
