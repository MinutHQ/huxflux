import type { LoroDoc } from "loro-crdt/base64"

import type { Report } from "../src/index.ts"
import { Parts } from "../src/page/parts.ts"
import { PAGE } from "./cabin.ts"
import { Pane, make } from "./pane.ts"
import { PretendHub } from "./pretendHub.ts"

const DELAY_MS = 40
const AGENT_MS = 4000
const hub = new PretendHub(PAGE, DELAY_MS, "html")

function addPane(parent: Element, title: string, name: string): void {
  let editor: string | null = null
  let isOn = true
  const pane = new Pane(
    parent,
    title,
    (report: Report) => {
      if (report.type === "connect" && !isOn) setTimeout(() => pane.do({ type: "offline" }))
      else if (report.type === "connect") editor = hub.open(name, title, report.query, (command) => isOn && pane.do(command))
      else if (report.type === "send") {
        if (isOn && editor) hub.receive(editor, report)
        else setTimeout(() => pane.do({ type: "answer", id: report.id, code: "no_connection" }))
      }
    },
    "html",
  )
  const label = make("label", pane.header, "switch")
  const box = make("input", label)
  box.type = "checkbox"
  box.checked = true
  label.append("Connected")
  box.onchange = () => {
    isOn = box.checked
    if (isOn) return pane.channel.connect()
    if (editor) hub.leave(editor)
    pane.do({ type: "offline" })
  }
  pane.start()
}

/** What an agent would publish: another price, a new sentence, and one more card. */
function agentWorks(round: number): (doc: LoroDoc) => void {
  return (doc) => {
    const parts = new Parts(doc)
    const all = (parent?: Parameters<Parts["children"]>[0]): ReturnType<Parts["children"]> =>
      parts.children(parent).flatMap((id) => [id, ...all(id)])
    const find = (words: string) => all().find((id) => parts.now(id).text?.toString().includes(words))
    const replace = (old: string, now: string) => {
      const id = find(old)
      const text = id && parts.now(id).text
      const at = text ? text.toString().indexOf(old) : -1
      if (text) parts.edit(text, [{ from: at, to: at + old.length, insert: now }])
    }
    replace("for two nights", "for three nights")
    replace("Bring warm socks.", `Bring warm socks. <em>The agent was here ${round === 0 ? "once" : `${round + 1} times`}.</em>`)
    const last = find("Sauna")
    const card = last && parts.parent(last)
    if (!card || round > 0) return
    const made = parts.duplicate(card)
    const [title, text] = parts.children(made)
    const write = (id: typeof title, words: string) => {
      const old = id && parts.now(id).text
      if (old) parts.edit(old, [{ from: 0, to: old.length, insert: words }])
    }
    write(title, "Boat")
    write(text, "Two oars, and a map of the islands.")
  }
}

/** The lines of the file. Those that are different from the beginning are marked, and all others are letter for letter the same. */
function addFile(parent: Element): void {
  const box = make("details", parent, "file")
  const title = make("summary", box, "", "The file")
  const count = make("span", title)
  const lines = make("pre", box)
  lines.tabIndex = 0
  box.ontoggle = () => {
    const first = lines.querySelector<HTMLElement>(".changed")
    if (first) lines.scrollTop = first.offsetTop - lines.offsetTop - 60
  }
  const before = PAGE.split("\n")
  const show = () => {
    const now = hub.text.split("\n")
    const left = new Map<string, number>()
    for (const line of before) left.set(line, (left.get(line) ?? 0) + 1)
    lines.replaceChildren()
    let changed = 0
    for (const line of now) {
      const known = left.get(line) ?? 0
      left.set(line, known - 1)
      if (known < 1) changed += 1
      make("span", lines, known > 0 ? "" : "changed", `${line.length > 300 ? `${line.slice(0, 300)} …` : line}\n`)
    }
    count.textContent = changed === 0 ? " as it was" : ` ${changed} of ${now.length} lines are different`
  }
  hub.listen(show)
  show()
}

const top = make("div", document.body, "top")
make("h1", top, "", "Editing a page together")
make("p", top, "", "Everything stays in this page. Click words to change them, and drag a block with its blue handle.")
const agent = make("button", top, "", "Agent makes a new version")
let round = 0
agent.onclick = () => {
  const work = agentWorks(round)
  round += 1
  agent.disabled = true
  agent.textContent = "Agent works. Keep writing."
  hub.agentWorks(AGENT_MS, work, () => {
    agent.disabled = false
    agent.textContent = "Agent makes a new version"
  })
}
const panes = make("main", document.body, "panes")
addPane(panes, "Window 1", "Ada")
addPane(panes, "Window 2", "Grace")
addFile(document.body)
