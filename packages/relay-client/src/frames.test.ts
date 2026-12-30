import { describe, expect, it } from "vitest"
import { FrameReader } from "./frames"

const TEXT = ": hello\n\nid: 4\nevent: agent.changed\ndata: {\"name\":\"å\"}\n\ndata: a\r\ndata: b\r\n\r\nid: 9\n\n"

describe("FrameReader", () => {
  it("finds the same events wherever the parts end", () => {
    const bytes = new TextEncoder().encode(TEXT)
    for (let size = 1; size <= bytes.length; size += 1) {
      const reader = new FrameReader()
      const found = []
      for (let at = 0; at < bytes.length; at += size) found.push(...reader.read(bytes.slice(at, at + size)))
      expect(found, `parts of ${size}`).toEqual([
        { id: "4", event: "agent.changed", data: '{"name":"å"}' },
        { id: undefined, event: "message", data: "a\nb" },
      ])
    }
  })

  it("keeps an event that isn't complete", () => {
    const reader = new FrameReader()
    expect(reader.read(new TextEncoder().encode("data: a\n"))).toEqual([])
    expect(reader.read(new TextEncoder().encode("\n"))).toHaveLength(1)
  })
})
