import type { LoroText } from "loro-crdt/base64"

const MARK = "\ufeff"

/** The file can begin with a byte order mark and have `\r\n`. The editor has neither. This finds the same place in both. */
export class Places {
  /** Where each `\r` of a line break is in the file. */
  private returns: number[] = []
  /** The length of the byte order mark. */
  private start = 0
  /** What a new line of the user gets. */
  readonly added: "\n" | "\r\n"

  constructor(private text: LoroText) {
    const all = text.toString()
    const first = all.indexOf("\n")
    this.added = first > 0 && all[first - 1] === "\r" ? "\r\n" : "\n"
    this.look()
  }

  /** As the editor has it. */
  get shown(): string {
    return this.text.toString().slice(this.start).replaceAll("\r\n", "\n")
  }

  get hasReturns(): boolean {
    return this.returns.length > 0
  }

  /** Without `\r\n`. */
  get length(): number {
    return this.text.length - this.start
  }

  /** After every change that has to do with one. */
  look(): void {
    const all = this.text.toString()
    this.returns = []
    this.start = all.startsWith(MARK) ? 1 : 0
    for (let at = all.indexOf("\r\n"); at >= 0; at = all.indexOf("\r\n", at + 2)) this.returns.push(at)
  }

  private count(isBefore: (place: number, at: number) => boolean): number {
    let low = 0
    let high = this.returns.length
    while (low < high) {
      const middle = (low + high) >> 1
      if (isBefore(this.returns[middle] ?? 0, middle)) low = middle + 1
      else high = middle
    }
    return low
  }

  /** The end of a line is before its `\r`, so nobody gets in between. */
  toFile(shown: number): number {
    const at = shown + this.start
    return at + this.count((place, before) => place - before < at)
  }

  toShown(inFile: number): number {
    return Math.max(inFile - this.count((place) => place < inFile) - this.start, 0)
  }
}
