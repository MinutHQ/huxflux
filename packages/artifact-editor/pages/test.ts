import { Pane, make } from "./pane.ts"
import { PretendHub } from "./pretendHub.ts"

declare global {
  interface Window {
    /** Opens two editors with this text. */
    begin: (text: string, kind?: "markdown" | "html") => void
    hub: PretendHub
    followed: string[]
    loads: string[]
  }
}

window.followed = []
window.loads = []
window.begin = (text, kind = "markdown") => {
  window.hub = new PretendHub(text, 5, kind)
  const panes = make("main", document.body, "panes")
  for (const name of ["Ada", "Grace"]) {
    let editor = ""
    const pane = new Pane(panes, name, (report) => {
      if (report.type === "connect") editor = window.hub.open(name, "test", report.query, (command) => pane.do(command))
      else if (report.type === "send") window.hub.receive(editor, report)
      else if (report.type === "load") window.loads.push(report.path)
    }, kind)
    pane.start()
  }
}
window.open = (url) => {
  window.followed.push(String(url))
  return null
}
