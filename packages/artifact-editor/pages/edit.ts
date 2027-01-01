import { HubConnection, type Report } from "../src"
import { Hub, publishing } from "./hub"
import { Pane, make } from "./pane"
import { TEXT, nextVersion } from "./trip"

const AGENT_MS = 4000

interface Artifact {
  number: number
  title: string
  agent: string
  versions: Array<{ number: number; made_by: unknown }>
}

async function start(): Promise<void> {
  const given = new URLSearchParams(location.hash.slice(1))
  const [url, token, artifact] = ["hub", "token", "artifact"].map((name) => given.get(name))
  if (!url || !token || !artifact) throw new Error("Open the address that the command printed.")
  const name = given.get("name") ?? `Window ${Math.floor(Math.random() * 900 + 100)}`
  const hub = await new Hub(url, token).pair(name)
  document.title = name
  const top = make("div", document.body, "top")
  make("h1", top, "", name)
  make("p", top, "", "This is a real hub. Open the same address in a second window.")
  addAgent(top, hub, `/v1/artifacts/${artifact}`)
  let connection: HubConnection | null = null
  const pane = new Pane(make("main", document.body, "panes"), "trip.md", (report: Report) => connection?.hear(report))
  const headers = { authorization: `Bearer ${hub.token}` }
  connection = new HubConnection({ url: `${url}/v1/artifacts/${artifact}/editing`, headers }, () => pane.channel)
  pane.start()
}

function addAgent(top: Element, hub: Hub, path: string): void {
  const button = make("button", top, "", "Agent makes a new version")
  button.onclick = async () => {
    button.disabled = true
    button.textContent = "Agent works. Keep writing."
    const load = async () => (await hub.ask<{ data: Artifact }>(path)).data
    const isMade = (one: { made_by: unknown }) => one.made_by != null
    const { number, agent, versions } = await load()
    const made = versions.filter(isMade).sort((one, other) => one.number - other.number)
    let text = TEXT
    for (let round = 0; round < made.length; round += 1) text = nextVersion(text, round)
    const wanted = publishing(text, { artifact: number, base: made.at(-1)?.number, text: "Another version." }, AGENT_MS)
    await hub.ask(`/v1/agents/${agent}/messages`, { text: wanted })
    await hub.until(async () => ((await load()).versions.filter(isMade).length > made.length ? true : undefined))
    button.disabled = false
    button.textContent = "Agent makes a new version"
  }
}

start().catch((error: unknown) => void make("p", document.body, "", String(error)))
