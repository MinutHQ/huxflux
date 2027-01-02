/** Stands in for an agent, so that everything around one can be tried without an account. It changes one thing after
 * the other, as an agent does: a word, a whole title, or a new part. */

import type { Work } from "@common-artifacts/editing"

/** What a step looks for, and what it makes of it. A step that doesn't fit is left out. */
type Step = [place: RegExp, to: string]

const MARKDOWN: Step[] = [
  [/^# Autumn trip$/m, "# Three days at the lake"],
  [/(We leave on \*\*Friday\*\* and come back on Sunday\.)/, "$1 The cabin is ours from five o'clock, and the stove needs an hour until it is warm."],
  [/^- \[ \] (Sleeping bags|Which colours.*)$/m, "- [x] $1"],
  [/^(1\. Train to the last stop)$/m, "$1, platform two"],
  [/^(\| Saturday \| Grace \|)$/m, "$1\n| Sunday | Everybody |"],
]
const PAGE: Step[] = [
  [/(<h1[^>]*>)The cabin by the lake/, "$1Three nights by the lake"],
  [/two nights/, "three nights"],
  [/( *)(<div class="card"><h3>Sauna<\/h3>.*<\/div>)/, '$1$2\n$1<div class="card"><h3>Canoe</h3><p>Under the big tree by the jetty.</p></div>'],
  [/Bring warm socks\./, "Bring warm socks, and something to read for the way over the lake."],
  [/--pine: #2f5d4a/, "--pine: #34506e"],
]
const ADDED = "The agent was here, while you were writing."

function atTheEnd(source: string, kind: string): string {
  if (kind !== "html") return `${source.trimEnd()}\n\n*${ADDED}*\n`
  return source.replace(/(\s*)<\/(main|body)>/, `$1  <p><em>${ADDED}</em></p>$1</$2>`)
}

/** Does all steps that fit, or writes a new line at the end if there are none. */
export async function workOn(work: Work, kind: string, pause: () => Promise<void>): Promise<void> {
  let isDone = false
  for (const [place, to] of kind === "html" ? PAGE : MARKDOWN) {
    if (!place.test(work.read())) continue
    await pause()
    // People may have changed this place meanwhile.
    const now = work.read()
    if (!place.test(now)) continue
    await work.write(now.replace(place, to))
    isDone = true
  }
  if (!isDone) {
    await pause()
    await work.write(atTheEnd(work.read(), kind))
  }
  // So that the last step is seen before the agent leaves.
  await pause()
}
