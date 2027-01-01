import type { Report } from "../src"
import { Pane, make } from "./pane"
import { PretendHub } from "./pretendHub"
import { TEXT, additions } from "./trip"

const DELAY_MS = 40
const AGENT_MS = 4000
const hub = new PretendHub(TEXT, DELAY_MS)

function addPane(parent: Element, title: string, name: string): void {
  let editor: string | null = null
  let isOn = true
  const pane = new Pane(parent, title, (report: Report) => {
    if (report.type === "connect" && !isOn) setTimeout(() => pane.do({ type: "offline" }))
    else if (report.type === "connect") {
      editor = hub.open(name, title, report.query, (command) => isOn && pane.do(command))
    } else if (report.type === "send") {
      if (isOn && editor) hub.receive(editor, report)
      else setTimeout(() => pane.do({ type: "answer", id: report.id, code: "no_connection" }))
    }
  })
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

const top = make("div", document.body, "top")
make("h1", top, "", "Editing together")
make("p", top, "", "Everything stays in this page. Turn a connection off, write in both, and turn it on again.")
const agent = make("button", top, "", "Agent makes a new version")
let round = 0
agent.onclick = () => {
  const now = round
  round += 1
  agent.disabled = true
  agent.textContent = "Agent works. Keep writing."
  hub.agentWorks(AGENT_MS, (text) => additions(text, now), () => {
    agent.disabled = false
    agent.textContent = "Agent makes a new version"
  })
}
const panes = make("main", document.body, "panes")
addPane(panes, "Window 1", "Ada")
addPane(panes, "Window 2", "Grace")
