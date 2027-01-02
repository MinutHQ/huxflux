import { cabinFiles } from "./cabin.ts"
import { TEXT, nextVersion } from "./trip.ts"

interface Thing {
  title: string
  /** What the agent wrote after this many new versions. */
  files: (round: number) => Record<string, string>
}

export const THINGS: Record<"markdown" | "html", Thing> = {
  markdown: {
    title: "Spring trip",
    files: (round) => {
      let text = TEXT
      for (let done = 0; done < round; done += 1) text = nextVersion(text, done)
      return { "trip.md": text }
    },
  },
  html: { title: "The cabin", files: cabinFiles },
}

export const thingOf = (kind: string | null): keyof typeof THINGS => (kind === "html" ? "html" : "markdown")
