const TYPES: ReadonlyMap<string, string> = new Map([
  ["avif", "image/avif"],
  ["bmp", "image/bmp"],
  ["css", "text/css"],
  ["csv", "text/csv"],
  ["gif", "image/gif"],
  ["glb", "model/gltf-binary"],
  ["gltf", "model/gltf+json"],
  ["htm", "text/html"],
  ["html", "text/html"],
  ["ico", "image/x-icon"],
  ["jpeg", "image/jpeg"],
  ["jpg", "image/jpeg"],
  ["js", "text/javascript"],
  ["json", "application/json"],
  ["markdown", "text/markdown"],
  ["md", "text/markdown"],
  ["mjs", "text/javascript"],
  ["mp3", "audio/mpeg"],
  ["mp4", "video/mp4"],
  ["ogg", "audio/ogg"],
  ["otf", "font/otf"],
  ["pdf", "application/pdf"],
  ["png", "image/png"],
  ["svg", "image/svg+xml"],
  ["ttf", "font/ttf"],
  ["txt", "text/plain"],
  ["wasm", "application/wasm"],
  ["wav", "audio/wav"],
  ["webm", "video/webm"],
  ["webp", "image/webp"],
  ["woff", "font/woff"],
  ["woff2", "font/woff2"],
  ["xml", "application/xml"],
])

/** What a file is by its name, without looking inside. */
export function mediaTypeOf(path: string): string {
  const name = path.slice(path.lastIndexOf("/") + 1)
  const dot = name.lastIndexOf(".")
  const known = dot < 0 ? undefined : TYPES.get(name.slice(dot + 1).toLowerCase())
  return known ?? "application/octet-stream"
}

export const KINDS = ["markdown", "html", "image", "video", "model", "pdf", "table", "file"] as const

/** The kind of an artifact that opens a file of this type. */
export function kindOf(type: string): (typeof KINDS)[number] {
  switch (type) {
    // An SVG can have scripts, so it needs the same protection as a page.
    case "image/svg+xml":
    case "text/html":
      return "html"
    case "text/markdown":
      return "markdown"
    case "application/pdf":
      return "pdf"
    case "text/csv":
      return "table"
  }
  const group = type.slice(0, type.indexOf("/"))
  return group === "image" || group === "video" || group === "model" ? group : "file"
}
