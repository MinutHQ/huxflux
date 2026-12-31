import { PageAnswers, type PageOptions } from "./page-data.ts"
import { BLOCKED, PROBED } from "./scripts.ts"

const LONGEST_MS = 10_000
const MOST_MESSAGES = 50

export interface BlockedContent {
  /** `not_allowed`: this host isn't allowed. `not_found`: no such file. `left`: the page tried to go elsewhere. */
  why: "not_allowed" | "not_found" | "left"
  /** From the page, so it can be any text. Show it as text only, never as a link. */
  address: string
}

/** Tells what a page could not load, each address once. Returns a function that stops it. */
export function watchPage(frame: HTMLIFrameElement, onBlocked: (content: BlockedContent) => void): () => void {
  const seen = new Set<string>()
  const listen = ({ source, data }: MessageEvent<unknown>) => {
    if (source !== frame.contentWindow || seen.size >= MOST_MESSAGES) return
    const { type, why, address } = fieldsOf(data)
    if (type !== BLOCKED || typeof address !== "string" || seen.has(address)) return
    if (why !== "not_allowed" && why !== "not_found" && why !== "left") return
    seen.add(address)
    onBlocked({ why, address: address.slice(0, 2000) })
  }
  addEventListener("message", listen)
  return () => removeEventListener("message", listen)
}

/**
 * Lets the page in the frame save data. It answers only for this artifact, and only while its page is in the frame:
 * **call the function that it returns before the frame shows something else,** and when you remove it.
 */
export function answerPage(frame: HTMLIFrameElement, options: PageOptions): () => void {
  // Only the frame gets it, but its origin has no name.
  const answers = new PageAnswers(options, (message) => frame.contentWindow?.postMessage(message, "*"))
  const listen = ({ source, data }: MessageEvent<unknown>) => {
    if (source !== null && source === frame.contentWindow) void answers.hear(data)
  }
  addEventListener("message", listen)
  return () => {
    removeEventListener("message", listen)
    answers.stop()
  }
}

const fieldsOf = (data: unknown): Record<string, unknown> =>
  typeof data === "object" && data !== null ? (data as Record<string, unknown>) : {}

/**
 * Whether this browser enforces every rule for pages of strangers. It finds out by trying them, which takes a few
 * seconds. If it can't tell, the answer is `false`: ask the person first, or show the text and preview.
 *
 * `probe` is the address where your server answers with `probeFile`.
 */
export async function canShowPages(probe: string): Promise<boolean> {
  if (!URL.canParse(probe)) return false
  const frames = ["", "strict"].map((path) => {
    const frame = document.createElement("iframe")
    // Not `display: none`, because browsers may not run such a frame.
    frame.style.cssText = "position:fixed;width:1px;height:1px;opacity:0;pointer-events:none;border:0"
    frame.setAttribute("sandbox", "allow-scripts")
    frame.src = new URL(path, probe).href
    return frame
  })
  const stop = new AbortController()
  try {
    const enough = new Promise<false>((resolve) => setTimeout(resolve, LONGEST_MS, false))
    const checked = Promise.all([allRulesHold(frames[0], stop.signal), staysClosed(frames[1], stop.signal)])
    document.body.append(...frames)
    return await Promise.race([checked.then((all) => all.every(Boolean)), enough])
  } catch {
    return false
  } finally {
    stop.abort()
    for (const frame of frames) frame.remove()
  }
}

type Found = Record<string, unknown>

function heard(frame: HTMLIFrameElement | undefined, signal: AbortSignal, on: (type: unknown, found: Found) => void) {
  const listen = ({ source, data }: MessageEvent<unknown>) => {
    const { type, found, ...rest } = fieldsOf(data)
    if (frame && source === frame.contentWindow) on(type, type === PROBED ? fieldsOf(found) : rest)
  }
  addEventListener("message", listen, { signal })
}

/** Whether it knows the header that stops connections, and keeps a page from leaving. */
async function staysClosed(frame: HTMLIFrameElement | undefined, signal: AbortSignal): Promise<boolean> {
  const isRefused = new Promise<boolean>((resolve) => {
    heard(frame, signal, (_, found) => found.step === "strict" && resolve(found.own === "refused"))
  })
  const stayed = new Promise<boolean>((resolve) => {
    heard(frame, signal, (type, { why }) => type === BLOCKED && why === "left" && resolve(true))
  })
  return (await isRefused) && (await stayed)
}

async function allRulesHold(frame: HTMLIFrameElement | undefined, signal: AbortSignal): Promise<boolean> {
  let isConnected = false
  const tried = new Promise<Found>((resolve) => {
    heard(frame, signal, (type, found) => {
      if (type !== PROBED) return
      if (found.step === "connected") isConnected = true
      if (found.step === "tried") resolve(found)
    })
  })
  const { origin, storage, above, own, outside, refusals } = await tried
  const isApart = origin === "null" && storage === "SecurityError" && above === "SecurityError"
  if (!isApart || own !== "worked" || outside !== "refused" || refusals === 0) return false
  // A refused connection of the page only stays silent. So this makes one here, where it's allowed. If that works and
  // the page's earlier one still doesn't, the browser has refused it. If this fails too, nobody can tell.
  const took = await connectHere()
  await new Promise((resolve) => setTimeout(resolve, 1000 + 2 * took))
  return !isConnected
}

/** Connects this page to itself. Returns how many milliseconds it took, and never returns if it isn't possible. */
async function connectHere(): Promise<number> {
  const started = performance.now()
  const [one, other] = [new RTCPeerConnection(), new RTCPeerConnection()]
  one.onicecandidate = ({ candidate }) => void (candidate && other.addIceCandidate(candidate))
  other.onicecandidate = ({ candidate }) => void (candidate && one.addIceCandidate(candidate))
  const opened = new Promise((resolve) => (one.createDataChannel("x").onopen = resolve))
  const pass = (from: RTCPeerConnection, to: RTCPeerConnection) =>
    from.localDescription ? to.setRemoteDescription(from.localDescription) : Promise.reject(new Error("no description"))
  try {
    await one.setLocalDescription(await one.createOffer())
    await pass(one, other)
    await other.setLocalDescription(await other.createAnswer())
    await pass(other, one)
    await opened
    return performance.now() - started
  } finally {
    one.close()
    other.close()
  }
}
