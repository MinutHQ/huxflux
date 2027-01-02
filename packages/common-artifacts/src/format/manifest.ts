import { strictProblems } from "./json.ts"
import { KINDS, kindOf, mediaTypeOf } from "./media-types.ts"
import { ManifestError, type Rule } from "./problems.ts"
import { manifestProblems } from "./rules.ts"
import { sha256 } from "./sha256.ts"

export interface PackedFile {
  path: string
  type: string
  size: number
  sha256: string
}

/** What a page saves under one name. A missing field has the first of its values. */
export interface Collection {
  add?: "use" | "write"
  see?: "all" | "own"
  change?: "own" | "all"
  onePerPerson?: boolean
}

export interface ManifestFields {
  title: string
  /** What it shows, for people and agents that can't see it. */
  text: string
  /** One of `KINDS`, or a domain in reverse such as `com.acme.molecule`. */
  kind: string
  /** The path of the file to open. */
  entry: string
  /** The path of a small picture. */
  preview?: string
  /** Hosts that the page wants to reach. A request, never a permission. */
  network: string[]
  /** A claim, which nobody has checked. */
  madeBy?: { name: string }
  data?: Record<string, Collection>
}

export interface Manifest extends ManifestFields {
  format: 1
  files: PackedFile[]
  /** Fields of a newer version of the protocol. */
  [later: string]: unknown
}

export interface SealedManifest {
  /** The SHA-256 of `bytes`. */
  id: string
  /** Save and send exactly these. Writing the manifest again can change them. */
  bytes: Uint8Array
  manifest: Manifest
}

export type NewManifest = Pick<ManifestFields, "title" | "text"> &
  Partial<ManifestFields> & {
    /** From `describeFile`. */
    files: PackedFile[]
  }

const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })

const refusal = (field: string, rule: Rule, text: string) => new ManifestError([{ field, rule, text }])

/**
 * Reads the manifest of a version, and checks every rule. With `id`, also checks that it's this version.
 *
 * @throws {ManifestError}
 */
export function readManifest(source: Uint8Array | string, id?: string): SealedManifest {
  const bytes = typeof source === "string" ? new TextEncoder().encode(source) : source.slice()
  const actual = sha256(bytes)
  if (id !== undefined && id !== actual) throw refusal("", "id", `The manifest's ID is ${actual} instead of ${id}.`)
  const json = decoded(bytes)
  if (typeof source === "string" && json !== source) throw refusal("", "json", "The manifest has half of a letter.")
  const fields = parsed(json)
  const problems = [...strictProblems(json), ...manifestProblems(fields)]
  if (problems.length > 0) throw new ManifestError(problems)
  return { id: actual, bytes, manifest: { ...(fields as Manifest), network: (fields as Partial<Manifest>).network ?? [] } }
}

function decoded(bytes: Uint8Array): string {
  try {
    return decoder.decode(bytes)
  } catch {
    throw refusal("", "json", "The manifest isn't UTF-8.")
  }
}

function parsed(json: string): unknown {
  let fields: unknown
  try {
    fields = JSON.parse(json)
  } catch (error) {
    throw refusal("", "json", `The manifest isn't JSON: ${error instanceof Error ? error.message : "unreadable"}`)
  }
  if (typeof fields !== "object" || fields === null) return fields
  // These two can be written as `null` if they are missing.
  return Object.fromEntries(Object.entries(fields).filter(([name, value]) => value !== null || !isOptional(name)))
}

const isOptional = (name: string) => name === "preview" || name === "madeBy" || name === "data"

/**
 * Makes the manifest of a new version. Without `kind` and `entry`, they follow from the files.
 *
 * @throws {ManifestError}
 */
export function makeManifest(fields: NewManifest): SealedManifest {
  const { title, text, files, preview, network = [], madeBy, data, ...rest } = fields
  const { entry = entryOf(files, rest.kind), kind = kindOf(typeOf(files, entry)), ...later } = rest
  const manifest = { ...later, format: 1, kind, title, entry, files, text, preview, network, madeBy, data }
  const order = ["format", "kind", "title", "entry", "files", "text", "preview", "network", "madeBy", "data"]
  const sorted = Object.fromEntries([...order, ...Object.keys(later)].map((name) => [name, manifest[name as keyof typeof manifest]]))
  if (!(KINDS as readonly string[]).includes(kind) && !/^[^\s.]+(\.[^\s.]+)+$/.test(kind)) {
    throw refusal("kind", "kind", `must be ${KINDS.join(", ")}, or a domain in reverse such as com.acme.molecule`)
  }
  return readManifest(JSON.stringify(sorted))
}

const typeOf = (files: PackedFile[], path: string) => files.find((file) => file.path === path)?.type ?? mediaTypeOf(path)

/** `index.html` if there is one, otherwise the first file that fits. */
function entryOf(files: PackedFile[], kind: string | undefined): string {
  const fits = (file: PackedFile) => kind === undefined || kindOf(file.type) === kind
  const index = files.find((file) => file.path === "index.html" && fits(file))
  return (index ?? files.find(fits) ?? files[0])?.path ?? ""
}
