import { Pane, make } from "./pane"
import { PretendHub } from "./pretendHub"

declare global {
  interface Window {
    /** Opens two editors with this text. */
    begin: (text: string) => void
    hub: PretendHub
    followed: string[]
  }
}

window.followed = []
window.begin = (text) => {
  window.hub = new PretendHub(text, 5)
  const panes = make("main", document.body, "panes")
  for (const name of ["Ada", "Grace"]) {
    let editor = ""
    const pane = new Pane(panes, name, (report) => {
      if (report.type === "connect") editor = window.hub.open(name, "test", report.query, (command) => pane.do(command))
      else if (report.type === "send") window.hub.receive(editor, report)
    })
    pane.start()
  }
}
window.open = (url) => {
  window.followed.push(String(url))
  return null
}
