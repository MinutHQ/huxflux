export interface FilePart {
  offset: number
  length: number
}

/** `null` for the whole file, which is also a right answer to several parts at once. */
export function partOf(range: string | null, size: number): FilePart | "outside" | null {
  const [, from = "", to = ""] = /^bytes=(\d*)-(\d*)$/i.exec(range ?? "") ?? []
  if (from === "" && to === "") return null
  if (from === "") {
    const length = Math.min(Number(to), size)
    return length === 0 ? "outside" : { offset: size - length, length }
  }
  const offset = Number(from)
  const last = to === "" ? size - 1 : Math.min(Number(to), size - 1)
  if (to !== "" && Number(to) < offset) return null
  return offset >= size ? "outside" : { offset, length: last - offset + 1 }
}
