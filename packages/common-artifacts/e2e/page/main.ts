import { answerPage, canShowPages, watchPage, type BlockedContent, type PageRecord } from "../../src/view/index.ts"

declare global {
  interface Window {
    canShowPages: typeof canShowPages
    blocked: BlockedContent[]
    said: unknown[]
    stopPage: () => void
  }
}

/** A home with one collection, where records only get added. */
function savedHere() {
  const records: PageRecord[] = []
  return {
    list: async () => ({ items: [...records], after: String(records.length) }),
    changes: async (_: unknown, { after }: { after: string }) =>
      ({ changed: records.slice(Number(after)), removed: [], after: String(records.length) }),
    add: async (_: unknown, { value }: { value: unknown }) => {
      const record = { id: `r${records.length}`, value, rev: 1, createdAt: new Date(0) }
      records.push(record)
      return record
    },
    change: () => Promise.reject(new Error("not here")),
    remove: () => Promise.reject(new Error("not here")),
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
  window.stopPage = answerPage(frame, {
    artifactId: "a", collections: { votes: {} }, data: savedHere(), can: ["read", "use"],
    me: { id: "p_1", name: "Ada" }, ask: async () => true,
  })
}
