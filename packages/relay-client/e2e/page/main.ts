import * as client from "../../src/index"

declare global {
  interface Window {
    client: typeof client
    /** What was in the address when the page opened. */
    link: string | null
    addressAtStart: string
    hub: client.RemoteHub
    events: client.HubEvent[]
    isConnected: boolean
  }
}

window.link = client.takeLink()
window.addressAtStart = window.location.href
window.client = client
