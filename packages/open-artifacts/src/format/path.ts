const LONGEST = 1024
const encoder = new TextEncoder()

/** Why this can't be the path of a file in an artifact, or `null` if it can. */
export function pathProblem(path: string): string | null {
  if (path === "") return "must not be empty"
  if (encoder.encode(path).length > LONGEST) return `must have at most ${LONGEST} bytes`
  if (path.startsWith("/")) return 'must be relative, so it can\'t start with "/"'
  if (path.includes("\\")) return 'must use "/" and not "\\"'
  if (/\p{Cc}/u.test(path)) return "must not contain control characters"
  const parts = path.split("/")
  if (parts.includes("..")) return 'must not contain ".."'
  if (parts.includes(".")) return 'must not contain "." as a folder or name'
  if (parts.includes("")) return 'must not contain "//" or end with "/"'
  if ([...path.slice(0, 3)][1] === ":") return 'must not have ":" as its second character'
  return null
}
