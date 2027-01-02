/** Stands in for an agent, so that everything around one can be tried without an account. It reads a file and changes it. */

const MARKDOWN: Array<[RegExp, string]> = [
  [/^- \[ \] (Sleeping bags|Which colours.*)$/m, "- [x] $1"],
  [/^(1\. Train to the last stop)$/m, "$1, platform two"],
  [/^(\| Saturday \| Grace \|)$/m, "$1\n| Sunday | Everybody |"],
]
const PAGE: Array<[RegExp, string]> = [
  [/two nights/, "three nights"],
  [/( *)(<div class="card"><h3>Sauna<\/h3>.*<\/div>)/, '$1$2\n$1<div class="card"><h3>Canoe</h3><p>Under the big tree by the jetty.</p></div>'],
  [/--pine: #2f5d4a/, "--pine: #34506e"],
]
const ADDED = "The agent was here, while you were writing."

/** All changes that fit, or a new line at the end if there are none. */
export function changed(source: string, kind: string): string {
  let next = source
  for (const [place, to] of kind === "html" ? PAGE : MARKDOWN) next = next.replace(place, to)
  if (next !== source) return next
  if (kind !== "html") return `${source.trimEnd()}\n\n*${ADDED}*\n`
  return source.replace(/(\s*)<\/(main|body)>/, `$1  <p><em>${ADDED}</em></p>$1</$2>`)
}
