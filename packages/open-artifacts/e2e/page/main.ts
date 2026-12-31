import { canShowPages, watchPage, type BlockedContent } from "../../src/view/index.ts"

declare global {
  interface Window {
    canShowPages: typeof canShowPages
    blocked: BlockedContent[]
  }
}

// The app of the tests: it has something to lose, and shows a page in a frame.
localStorage.setItem("token", "secret")
document.cookie = "token=secret"
window.canShowPages = canShowPages
window.blocked = []
const page = new URLSearchParams(location.search).get("page")
if (page) {
  const frame = document.createElement("iframe")
  frame.setAttribute("sandbox", "allow-scripts")
  frame.src = page
  document.body.append(frame)
  watchPage(frame, (content) => window.blocked.push(content))
}
