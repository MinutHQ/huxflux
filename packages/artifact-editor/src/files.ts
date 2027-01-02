import type { Version } from "./messages.ts"

interface Manifest {
  entry: string
  files: Array<{ path: string; type: string; sha256: string; size: number }>
}

/** What a page can show while it is edited. Everything else has to wait for the real page. */
const SHOWN = /^(image\/|font\/|text\/css)/
const LARGEST = 10_000_000

/** The path of a file of an artifact, as the page that `entry` names would find it. `null` if it is outside. */
export function resolved(entry: string, address: string): string | null {
  const parts = entry.split("/").slice(0, -1)
  let path = address.replace(/[?#].*$/s, "")
  try {
    path = decodeURIComponent(path)
  } catch {
    return null
  }
  if (path === "" || path.startsWith("/")) return null
  for (const part of path.split("/")) {
    if (part === ".") continue
    if (part !== "..") parts.push(part)
    else if (parts.pop() === undefined) return null
  }
  return parts.join("/")
}

/** Loads the files next to a page, from the newest version that the editor knows. */
export class ArtifactFiles {
  private manifests = new Map<Version, Promise<Manifest | null>>()

  /** Both are addresses. `files` comes before the hash of a file, and `ask` adds what the server wants to see. */
  constructor(
    private artifact: string,
    private files: string,
    private ask: (url: string) => Promise<Response>,
  ) {}

  private async read(version: Version): Promise<Manifest | null> {
    const answer = await this.ask(`${this.artifact}/versions/${version}`)
    return answer.ok ? ((await answer.json()) as Manifest) : null
  }

  /** As a `data:` address, or `null` if there is no such file. */
  async load(version: Version, address: string): Promise<string | null> {
    const reading = this.manifests.get(version) ?? this.read(version).catch(() => null)
    this.manifests.set(version, reading)
    const manifest = await reading
    // So that the next one tries again.
    if (!manifest) this.manifests.delete(version)
    const path = manifest && resolved(manifest.entry, address)
    const file = manifest?.files.find((one) => one.path === path)
    if (!file || !SHOWN.test(file.type) || file.size > LARGEST) return null
    const answer = await this.ask(`${this.files}${file.sha256}`)
    if (!answer.ok) return null
    const bytes = new Uint8Array(await answer.arrayBuffer())
    let letters = ""
    for (let at = 0; at < bytes.length; at += 32_768) letters += String.fromCharCode(...bytes.subarray(at, at + 32_768))
    return `data:${file.type};base64,${btoa(letters)}`
  }
}
