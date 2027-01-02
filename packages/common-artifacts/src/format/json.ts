import type { Problem } from "./problems.ts"

const DEEPEST = 127
const TOKEN = /"[^"\\]*(?:\\.[^"\\]*)*"|[{}[\]:,]|[^\s{}[\]:,"]+/g

/** Fields that the protocol knows, by the place of the object that has them. */
const KNOWN: [RegExp, Set<string>][] = [
  [/^$/, new Set(["format", "kind", "title", "entry", "files", "text", "preview", "network", "madeBy", "data"])],
  [/^files\[\d+\]$/, new Set(["path", "type", "size", "sha256"])],
  [/^madeBy$/, new Set(["name"])],
  [/^data\.[^.]*$/, new Set(["add", "see", "change", "onePerPerson"])],
]
const WHOLE_NUMBER = /^(?:format|files\[\d+\]\.size)$/

interface Level {
  place: string
  keys: Set<string> | null
  /** The field or position that comes next. */
  key: string
  index: number
}

const placeOf = ({ place, keys, key, index }: Level) =>
  keys ? (place ? `${place}.${key}` : key) : `${place}[${index}]`

/**
 * What `JSON.parse` lets through and other readers don't: a field twice, `1.0` for `1`, half of a letter, and numbers
 * that are too large. Then not all systems would agree on what a version says. The text is valid JSON already.
 */
export function strictProblems(json: string): Problem[] {
  const problems: Problem[] = []
  const say = (field: string, text: string) => problems.push({ field, rule: "json", text })
  const levels: Level[] = []
  let before = ""
  for (const [token] of json.matchAll(TOKEN)) {
    const level = levels.at(-1)
    if (token === "{" || token === "[") {
      if (levels.length >= DEEPEST) return [{ field: "", rule: "json", text: "The manifest is nested too deeply." }]
      levels.push({ place: level ? placeOf(level) : "", keys: token === "{" ? new Set() : null, key: "", index: 0 })
    } else if (token === "}" || token === "]") {
      levels.pop()
    } else if (token === "," && level) {
      level.index += 1
    } else if (token.startsWith('"')) {
      const text = JSON.parse(token) as string
      if (/\p{Surrogate}/u.test(text)) say(level ? placeOf(level) : "", "has half of a letter, such as \\ud83d alone")
      if (level?.keys && before !== ":") {
        level.key = text
        const isKnown = KNOWN.some(([place, fields]) => place.test(level.place) && fields.has(text))
        if (isKnown && level.keys.has(text)) say(placeOf(level), "must be there only once")
        level.keys.add(text)
      }
    } else if (level && /^[-\d]/.test(token)) {
      const place = placeOf(level)
      if (WHOLE_NUMBER.test(place) && !/^(?:\d+|-[1-9]\d*)$/.test(token)) say(place, "must be a whole number, without a point or sign")
      else if (!Number.isFinite(Number(token))) say(place, "is too large")
    }
    before = token
  }
  return problems
}
