/** What people and agents write in the pages for trying. */
export const TEXT = `# Spring trip

We leave on **Friday** and come back on Sunday. Write in both windows at the same time, and see what happens.

## What to bring

- [x] Tent
- [ ] Sleeping bags
- [ ] A warm jumper, because the nights are *cold*

## The way

1. Train to the lake
2. Boat to the other side
3. Two hours on foot, see [the map](https://www.openstreetmap.org)

> The boat only goes until six.

| Day | Who cooks |
| --- | --- |
| Friday | Ada |
| Saturday | Grace |

\`\`\`
bring = tent + food
\`\`\`
`

/** What the agent replaces, the first time and the second time. */
const ROUNDS: Array<Array<[old: string, added: string]>> = [
  [
    ["# Spring trip", " to the lake"],
    ["Sleeping bags", "\n- [ ] Head torches"],
  ],
  [
    ["until six", ", and not at all on Sundays"],
    ["| Saturday | Grace |", "\n| Sunday | Everybody |"],
  ],
]

export interface Addition {
  at: number
  text: string
}

/** What the agent adds to a text, the last one first. */
export function additions(text: string, round: number): Addition[] {
  const times = round === 0 ? "once" : `${round + 1} times`
  const found: Addition[] = [{ at: text.length, text: `\n*The agent was here ${times}.*\n` }]
  for (const [old, added] of ROUNDS[round % ROUNDS.length] ?? []) {
    const at = text.indexOf(old)
    if (at < 0) continue
    // A new line comes after the whole old one, whatever people added there.
    const end = added.startsWith("\n") ? text.indexOf("\n", at) : at + old.length
    found.push({ at: end < 0 ? text.length : end, text: added })
  }
  return found.sort((one, other) => other.at - one.at)
}

export function nextVersion(text: string, round: number): string {
  return additions(text, round).reduce((all, { at, text: added }) => all.slice(0, at) + added + all.slice(at), text)
}
