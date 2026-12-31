import type { Manifest } from "../format/manifest.ts"
import { pathProblem } from "../format/path.ts"
import { ArtifactError } from "../errors.ts"
import { checkedFolder, encodedPath } from "./addresses.ts"
import { outerHeaders } from "./headers.ts"
import { RELAY, RELAY_HASH } from "./scripts.ts"

const STYLE = "html,body,iframe{margin:0;border:0;padding:0;width:100%;height:100%;display:block}"

export interface OuterPage {
  html: string
  headers: Record<string, string>
}

export interface OuterOptions {
  /** The full address of the folder with the files of this version. The same as for `pageFile`. */
  folder: string
  /** The address of your app, such as `https://app.example.com/`. Then nobody else can show the page in a frame. */
  embedder?: string
}

/**
 * The page to open in a frame of your app. It has a frame with the artifact's page, and decides where that may go.
 * Check who is asking first.
 */
export function outerPage(manifest: Pick<Manifest, "entry">, { folder, embedder }: OuterOptions): OuterPage {
  const problem = pathProblem(manifest.entry)
  if (problem) throw new ArtifactError("invalid", `entry: ${problem}`)
  const address = `${checkedFolder(folder)}${encodedPath(manifest.entry)}`
  const html =
    `<!doctype html><title>Artifact</title><style>${STYLE}</style>` +
    `<iframe sandbox="allow-scripts" src="${address}"></iframe><script>${RELAY}</script>`
  const headers = outerHeaders(folder, RELAY_HASH, embedder)
  return { html, headers: { "content-type": "text/html; charset=utf-8", ...headers } }
}
