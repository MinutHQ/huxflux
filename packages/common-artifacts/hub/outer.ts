// Runs in the outer page when an app of Huxflux shows an artifact in a web view of its own. There is no page of the app
// around it, so it asks the app with requests, which the app answers itself. Not part of the package.

import { ArtifactError, type ErrorCode } from "../src/errors.ts"
import { PageAnswers, type Message, type PageData, type PageOptions, type PageRecord } from "../src/view/page-data.ts"

interface Opened {
  /** Requests to addresses that start like this are for the app. The page inside doesn't know it. */
  ask: string
  collections: string[]
  agreed: boolean
}

/** More than the largest record has. An address can't have any length. */
const MOST_LETTERS = 100_000
const MOST_WAITING = 50
const PAUSE = 1000

function encoded(text: string): string {
  const letters = Array.from(new TextEncoder().encode(text), (byte) => String.fromCharCode(byte))
  return btoa(letters.join("")).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "")
}

async function send<T>(ask: string, asked: Message, signal?: AbortSignal): Promise<T> {
  const text = JSON.stringify(asked)
  if (text.length > MOST_LETTERS) throw new ArtifactError("too_large", "This is too much for one record.")
  const response = await fetch(ask + encoded(text), { cache: "no-store", ...(signal && { signal }) })
  const { result, error } = (await response.json()) as { result?: T; error?: { code: string; message: string } }
  if (result !== undefined) return result
  if (error === undefined || error.code === "unavailable") throw new Error("The home can't be reached")
  throw new ArtifactError(error.code as ErrorCode, error.message)
}

/** The app keeps the answer, and lets nothing through without a yes. `null` means that the person is still deciding. */
async function askPerson(ask: string): Promise<boolean> {
  for (;;) {
    const answer = await send<boolean | null>(ask, { do: "ask" })
    if (answer !== null) return answer
    await new Promise((resolve) => setTimeout(resolve, PAUSE))
  }
}

function dataOf(ask: string): PageData {
  return {
    list: ({ collection }, { cursor }) => send(ask, { do: "list", collection, ...(cursor !== undefined && { cursor }) }),
    changes: ({ collection }, { after, waitSeconds, signal }) =>
      send(ask, { do: "changes", collection, after, wait: waitSeconds }, signal),
    add: ({ collection }, { value, key }) => send<PageRecord>(ask, { do: "add", collection, key, value }),
    change: ({ collection }, { id, rev, value }) => send<PageRecord>(ask, { do: "change", collection, id, rev, value }),
    remove: async ({ collection }, id) => void (await send(ask, { do: "remove", collection, id })),
  }
}

function answerFrame(frame: HTMLIFrameElement, { ask, collections, agreed }: Opened): void {
  let answers: PageAnswers | undefined
  let waiting: unknown[] | undefined
  const begin = async () => {
    const { can, me } = await send<Pick<PageOptions, "can" | "me">>(ask, { do: "start" })
    const options: PageOptions = {
      // The app knows which one it shows.
      artifactId: "",
      collections: Object.fromEntries(collections.map((name) => [name, {}])),
      data: dataOf(ask),
      can,
      me,
      hasAgreed: agreed,
      ask: () => askPerson(ask),
    }
    return new PageAnswers(options, (message) => frame.contentWindow?.postMessage(message, "*"))
  }
  addEventListener("message", ({ source, data }: MessageEvent<unknown>) => {
    if (source === null || source !== frame.contentWindow) return
    if (answers) return void answers.hear(data)
    if (waiting) return void (waiting.length < MOST_WAITING && waiting.push(data))
    const first = (waiting = [data])
    begin().then(
      (ready) => {
        answers = ready
        for (const message of first) void ready.hear(message)
      },
      // The page goes on without data, and can try again.
      () => (waiting = undefined),
    )
  })
}

const frame = document.querySelector("iframe")
const opened = document.querySelector('script[type="application/json"]')?.textContent
if (frame && opened) answerFrame(frame, JSON.parse(opened) as Opened)
