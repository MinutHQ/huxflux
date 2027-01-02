/** How words of an agent come in: one after the other out of nothing, on its colour, which then goes away. It is only
 * a look. The words are in the document at once, and nobody's cursor or typing waits for it. */

const LEVELS = 20
/** For one word. */
const WORD_MS = 1300
/** Until the last word begins, also in a long text. */
const ALL_MS = 700
const NEXT_MS = 45
const MOST_PIECES = 200
/** The words themselves are there after this part, and the colour begins to go. */
const SEEN = 0.3
const TINT = 22

type View = Window & typeof globalThis

/** The looks of words in one colour, from nothing until they look like all others. */
class Looks {
  private readonly known = new Map<string, string>()
  private readonly rules: CSSStyleSheet

  constructor(private readonly view: View) {
    this.rules = new view.CSSStyleSheet()
    view.document.adoptedStyleSheets.push(this.rules)
  }

  /** What `currentColor` means in a highlight isn't the colour of the words, so each colour gets rules of its own. */
  of(words: Element, agent: string): string {
    const { color } = this.view.getComputedStyle(words)
    const key = `${color} ${agent}`
    const name = this.known.get(key) ?? `editor-arriving-${this.known.size}`
    if (!this.known.has(key)) {
      this.known.set(key, name)
      for (let level = 0; level < LEVELS; level += 1) this.rules.insertRule(rule(`${name}-${level}`, level / LEVELS, color, agent))
    }
    return name
  }

  at(look: string, level: number): Highlight {
    const name = `${look}-${level}`
    const highlight = this.view.CSS.highlights.get(name) ?? new this.view.Highlight()
    this.view.CSS.highlights.set(name, highlight)
    return highlight
  }
}

function rule(name: string, at: number, color: string, agent: string): string {
  const here = Math.min(at / SEEN, 1)
  const words = here < 1 ? `color: color-mix(in srgb, ${color} ${Math.round(here * 100)}%, transparent);` : ""
  const tint = here < 1 ? TINT * here : TINT * (1 - (at - SEEN) / (1 - SEEN))
  return `::highlight(${name}) { ${words} background-color: color-mix(in srgb, ${agent} ${tint.toFixed(1)}%, transparent) }`
}

const looksOf = new WeakMap<Document, Looks>()

const isStill = () => matchMedia("(prefers-reduced-motion: reduce)").matches

/** Words with the space behind them, in at most so many pieces. */
function pieces(range: Range): Range[] {
  const page = range.startContainer.ownerDocument!
  const found: Range[] = []
  const look = (node: Text) => {
    const from = node === range.startContainer ? range.startOffset : 0
    const to = node === range.endContainer ? range.endOffset : node.length
    for (const { 0: word, index } of node.data.slice(from, to).matchAll(/\S+\s*|\s+/g)) {
      const piece = page.createRange()
      piece.setStart(node, from + index)
      piece.setEnd(node, from + index + word.length)
      found.push(piece)
    }
  }
  const root = range.commonAncestorContainer
  if (root.nodeType === Node.TEXT_NODE) look(root as Text)
  else {
    const walker = page.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    while (walker.nextNode()) if (range.intersectsNode(walker.currentNode)) look(walker.currentNode as Text)
  }
  return found
}

/** Shows that these words have just come from an agent. In a browser without highlights, they are simply there. */
export function arrive(ranges: Range[], agent: string): void {
  const page = ranges[0]?.startContainer.ownerDocument
  const view = page?.defaultView as View | null | undefined
  if (!page || !view?.Highlight || !view.CSS.highlights) return
  const looks = looksOf.get(page) ?? new Looks(view)
  looksOf.set(page, looks)
  const words = ranges.flatMap(pieces)
  const together = Math.ceil(words.length / MOST_PIECES)
  const next = Math.min(NEXT_MS, ALL_MS / (words.length / together))
  const going = words.map((range, place) => ({
    range,
    look: looks.of(range.startContainer.parentElement!, agent),
    from: Math.floor(place / together) * next,
    level: -1,
  }))
  const still = isStill()
  const start = performance.now()
  const draw = () => {
    const now = performance.now() - start
    let isGoing = false
    for (const one of going) {
      const part = Math.max(still ? now : now - one.from, 0) / WORD_MS
      const level = part >= 1 ? LEVELS : still ? Math.ceil(LEVELS * SEEN) : Math.floor(part * LEVELS)
      if (level !== one.level) {
        if (one.level >= 0 && one.level < LEVELS) looks.at(one.look, one.level).delete(one.range)
        if (level < LEVELS) looks.at(one.look, level).add(one.range)
        one.level = level
      }
      isGoing ||= level < LEVELS
    }
    // A page in the background gets no frames, and then there is nobody to see it either.
    if (isGoing) requestAnimationFrame(draw)
  }
  draw()
}

/** The same for a whole new block of a page, such as a card with a picture. */
export function arriveWhole(element: Element): void {
  if (isStill()) return
  const from = { opacity: 0, transform: "translateY(8px)" }
  element.animate([from, { opacity: 1, transform: "none" }], { duration: 450, easing: "cubic-bezier(.2, .7, .2, 1)" })
}
