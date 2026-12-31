import { pathProblem } from "./path.ts"
import type { Problem, Rule } from "./problems.ts"

const MOST_COLLECTIONS = 50
const COLLECTION_NAME = /^[A-Za-z0-9_-]{1,64}$/
const CHOICES = { add: ["use", "write"], see: ["all", "own"], change: ["own", "all"] }

type Fields = Record<string, unknown>

const isObject = (value: unknown): value is Fields =>
  typeof value === "object" && value !== null && !Array.isArray(value)

/** Collects everything that is wrong with a manifest. */
class Check {
  readonly problems: Problem[] = []

  say(field: string, rule: Rule, text: string): void {
    this.problems.push({ field, rule, text })
  }

  text(field: string, value: unknown, mustHaveText = false): value is string {
    if (value === undefined) this.say(field, "type", "is missing")
    else if (typeof value !== "string") this.say(field, "type", "must be a text")
    else if (mustHaveText && /^\p{White_Space}*$/u.test(value)) this.say(field, "empty", "must not be empty")
    else return true
    return false
  }

  /** Returns the paths of all files, or `null` if there is no list. */
  files(files: unknown): Set<string> | null {
    if (!Array.isArray(files)) {
      this.say("files", "type", files === undefined ? "is missing" : "must be a list")
      return null
    }
    const paths = new Set<string>()
    files.forEach((file: unknown, index) => this.#file(`files[${index}]`, file, paths))
    return paths
  }

  #file(place: string, file: unknown, paths: Set<string>): void {
    if (!isObject(file)) return this.say(place, "type", "must be an object")
    if (this.text(`${place}.path`, file.path)) {
      const problem = pathProblem(file.path)
      if (problem) this.say(`${place}.path`, "path", problem)
      else if (paths.has(file.path)) this.say(`${place}.path`, "twice", `"${file.path}" is there twice`)
      paths.add(file.path)
    }
    this.text(`${place}.type`, file.type)
    if (!Number.isSafeInteger(file.size) || (file.size as number) < 0) {
      this.say(`${place}.size`, "size", "must be the number of bytes")
    }
    if (typeof file.sha256 !== "string" || !/^[0-9a-f]{64}$/.test(file.sha256)) {
      this.say(`${place}.sha256`, "sha256", "must be 64 lowercase hexadecimal digits")
    }
  }

  isAmong(field: string, path: unknown, paths: Set<string> | null): void {
    if (this.text(field, path) && paths && !paths.has(path)) {
      this.say(field, "not_a_file", `"${path}" must be the path of one of the files`)
    }
  }

  data(data: unknown): void {
    if (!isObject(data)) return this.say("data", "type", "must be an object")
    const collections = Object.entries(data)
    if (collections.length > MOST_COLLECTIONS) {
      this.say("data", "collection", `must have at most ${MOST_COLLECTIONS} collections`)
    }
    for (const [name, collection] of collections) this.#collection(name, collection)
  }

  #collection(name: string, collection: unknown): void {
    const place = `data.${name.slice(0, 100)}`
    if (!COLLECTION_NAME.test(name)) {
      this.say(place, "collection", "must have a name of 1 to 64 letters from A to Z, digits, - or _")
    }
    if (!isObject(collection)) return this.say(place, "type", "must be an object")
    for (const [field, choices] of Object.entries(CHOICES)) {
      const value = collection[field]
      if (value !== undefined && !choices.some((choice) => choice === value)) {
        this.say(`${place}.${field}`, "collection", `must be ${choices.map((choice) => `"${choice}"`).join(" or ")}`)
      }
    }
    if (collection.onePerPerson !== undefined && typeof collection.onePerPerson !== "boolean") {
      this.say(`${place}.onePerPerson`, "type", "must be true or false")
    }
    if (collection.see === "own" && collection.change === "all") {
      this.say(`${place}.change`, "collection", 'must not be "all" if `see` is "own"')
    }
  }
}

/** Everything that is wrong with a manifest, apart from how its JSON is written. */
export function manifestProblems(manifest: unknown): Problem[] {
  const check = new Check()
  if (!isObject(manifest)) return [{ field: "", rule: "type", text: "A manifest must be a JSON object." }]
  if (manifest.format !== 1) {
    // Its other rules aren't known.
    return [{ field: "format", rule: "format", text: "must be 1, the only format that is known here" }]
  }
  check.text("kind", manifest.kind, true)
  check.text("title", manifest.title, true)
  check.text("text", manifest.text, true)
  const paths = check.files(manifest.files)
  check.isAmong("entry", manifest.entry, paths)
  if (manifest.preview !== undefined) check.isAmong("preview", manifest.preview, paths)
  if (manifest.network !== undefined) {
    const isList = Array.isArray(manifest.network) && manifest.network.every((host) => typeof host === "string")
    if (!isList) check.say("network", "type", "must be a list of hosts")
  }
  if (manifest.madeBy !== undefined) {
    if (isObject(manifest.madeBy)) check.text("madeBy.name", manifest.madeBy.name)
    else check.say("madeBy", "type", "must be an object with a name")
  }
  if (manifest.data !== undefined) check.data(manifest.data)
  return check.problems
}
