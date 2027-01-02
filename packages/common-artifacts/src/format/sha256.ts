const BLOCK = 64

/** The first 32 bits of what comes after the point of the square and cube roots of the first primes. */
function constants(): { start: number[]; rounds: number[] } {
  const primes: number[] = []
  for (let next = 2; primes.length < 64; next++) if (primes.every((prime) => next % prime !== 0)) primes.push(next)
  const fraction = (root: number) => ((root - Math.floor(root)) * 2 ** 32) | 0
  const firstEight = primes.slice(0, 8)
  return {
    start: firstEight.map((prime) => fraction(Math.sqrt(prime))),
    rounds: primes.map((prime) => fraction(Math.cbrt(prime))),
  }
}

const { start, rounds } = constants()
const K = Int32Array.from(rounds)
const turn = (value: number, by: number) => (value >>> by) | (value << (32 - by))

/** SHA-256 in parts, because browsers can only hash something that is completely in memory. */
export class Sha256 {
  readonly #state = Int32Array.from(start)
  readonly #words = new Int32Array(64)
  readonly #block = new Uint8Array(BLOCK)
  readonly #view = new DataView(this.#block.buffer)
  #filled = 0
  #size = 0

  /** Bytes so far. */
  get size(): number {
    return this.#size
  }

  update(bytes: Uint8Array): this {
    this.#size += bytes.length
    let at = 0
    if (this.#filled > 0) {
      at = Math.min(BLOCK - this.#filled, bytes.length)
      this.#block.set(bytes.subarray(0, at), this.#filled)
      this.#filled += at
      if (this.#filled < BLOCK) return this
      this.#mix(this.#view, 0)
    }
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length)
    for (; at + BLOCK <= bytes.length; at += BLOCK) this.#mix(view, at)
    this.#block.set(bytes.subarray(at))
    this.#filled = bytes.length - at
    return this
  }

  /** The hash as 64 lowercase hexadecimal digits. Nothing can be added after that. */
  digest(): string {
    const bits = this.#size * 8
    const end = new Uint8Array(this.#filled < 56 ? BLOCK - this.#filled : 2 * BLOCK - this.#filled)
    end[0] = 0x80
    const view = new DataView(end.buffer)
    view.setUint32(end.length - 8, Math.floor(bits / 2 ** 32))
    view.setUint32(end.length - 4, bits >>> 0)
    this.update(end)
    return [...this.#state].map((word) => (word >>> 0).toString(16).padStart(8, "0")).join("")
  }

  #mix(view: DataView, at: number): void {
    const words = this.#words
    for (let index = 0; index < 16; index++) words[index] = view.getInt32(at + index * 4)
    for (let index = 16; index < 64; index++) {
      const early = words[index - 15] as number
      const late = words[index - 2] as number
      const low = turn(early, 7) ^ turn(early, 18) ^ (early >>> 3)
      const high = turn(late, 17) ^ turn(late, 19) ^ (late >>> 10)
      words[index] = ((words[index - 16] as number) + low + (words[index - 7] as number) + high) | 0
    }
    // One by one, because taking an array apart here makes it many times slower.
    const state = this.#state
    let a = state[0] as number
    let b = state[1] as number
    let c = state[2] as number
    let d = state[3] as number
    let e = state[4] as number
    let f = state[5] as number
    let g = state[6] as number
    let h = state[7] as number
    for (let index = 0; index < 64; index++) {
      const high = turn(e, 6) ^ turn(e, 11) ^ turn(e, 25)
      const first = (h + high + ((e & f) ^ (~e & g)) + (K[index] as number) + (words[index] as number)) | 0
      const low = turn(a, 2) ^ turn(a, 13) ^ turn(a, 22)
      const second = (low + ((a & b) ^ (a & c) ^ (b & c))) | 0
      h = g
      g = f
      f = e
      e = (d + first) | 0
      d = c
      c = b
      b = a
      a = (first + second) | 0
    }
    state[0] = (state[0] as number) + a
    state[1] = (state[1] as number) + b
    state[2] = (state[2] as number) + c
    state[3] = (state[3] as number) + d
    state[4] = (state[4] as number) + e
    state[5] = (state[5] as number) + f
    state[6] = (state[6] as number) + g
    state[7] = (state[7] as number) + h
  }
}

export const sha256 = (bytes: Uint8Array): string => new Sha256().update(bytes).digest()
