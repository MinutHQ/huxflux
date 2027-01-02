/** One Server-Sent Event. */
export interface Frame {
  id: string | undefined
  event: string
  data: string
}

/** Reads Server-Sent Events as the HTML standard describes them, from parts that can end anywhere. */
export class FrameReader {
  #text = ""
  readonly #decoder = new TextDecoder()

  read(part: Uint8Array): Frame[] {
    this.#text += this.#decoder.decode(part, { stream: true })
    // A return at the very end can be the first half of a line's end.
    const complete = this.#text.endsWith("\r") ? this.#text.slice(0, -1) : this.#text
    const rest = this.#text.slice(complete.length)
    const blocks = complete.replace(/\r\n?/g, "\n").split("\n\n")
    this.#text = (blocks.pop() ?? "") + rest
    return blocks.map(frame).filter((found) => found !== null)
  }
}

function frame(block: string): Frame | null {
  const found: Frame = { id: undefined, event: "message", data: "" }
  const data: string[] = []
  for (const line of block.split("\n")) {
    const colon = line.indexOf(":")
    const name = colon === -1 ? line : line.slice(0, colon)
    const value = colon === -1 ? "" : line.slice(colon + 1).replace(/^ /, "")
    if (name === "data") data.push(value)
    else if (name === "id") found.id = value
    else if (name === "event") found.event = value
  }
  return data.length === 0 ? null : { ...found, data: data.join("\n") }
}
