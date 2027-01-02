import { EditingConnection, type Report } from "../src/index.ts"
import { Hub, publishing } from "./hub.ts"
import { Pane, make } from "./pane.ts"
import { THINGS, thingOf } from "./things.ts"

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
  const hub = await asBefore(new Hub(url, token), name)
  document.title = name
  const top = make("div", document.body, "top")
  make("h1", top, "", name)
  make("p", top, "", "This is a real hub. Open the same address in a second window.")
  const thing = thingOf(given.get("kind"))
  addAgent(top, hub, `/v1/artifacts/${artifact}`, thing)
  let connection: EditingConnection | null = null
  const pane = new Pane(make("main", document.body, "panes"), THINGS[thing].title, (report: Report) => connection?.hear(report), thing)
  const address = {
    url: `${url}/v1/artifacts/${artifact}/editing`,
    files: `${url}/v1/files/`,
    headers: { authorization: `Bearer ${hub.token}` },
    storage: localStorage,
    lost: (words: string) => pane.say(`These words couldn't be saved any more:\n${words}`),
  }
  connection = new EditingConnection(address, () => pane.channel)
  pane.start()
}

/** As the same app after the window was closed, so that what it still had can be sent. */
async function asBefore(hub: Hub, name: string): Promise<Hub> {
  const place = `token ${hub.token} ${name}`
  const known = localStorage.getItem(place)
  if (known) return new Hub(hub.url, known)
  const paired = await hub.pair(name)
  localStorage.setItem(place, paired.token)
  return paired
}

function addAgent(top: Element, hub: Hub, path: string, thing: keyof typeof THINGS): void {
  const button = make("button", top, "", "Agent makes a new version")
  button.onclick = async () => {
    button.disabled = true
    button.textContent = "Agent works. Keep writing."
    const load = async () => (await hub.ask<{ data: Artifact }>(path)).data
    const isMade = (one: { made_by: unknown }) => one.made_by != null
    const { number, agent, versions } = await load()
    const made = versions.filter(isMade).sort((one, other) => one.number - other.number)
    const wanted = publishing(THINGS[thing].files(made.length), { artifact: number, base: made.at(-1)?.number, text: "Another version." }, AGENT_MS)
    await hub.ask(`/v1/agents/${agent}/messages`, { text: wanted })
    await hub.until(async () => ((await load()).versions.filter(isMade).length > made.length ? true : undefined))
    button.disabled = false
    button.textContent = "Agent makes a new version"
  }
}

start().catch((error: unknown) => void make("p", document.body, "", String(error)))
