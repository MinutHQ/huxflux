import { expect, test } from "vitest"

import { add, has, link, MARKS, remove } from "./marks.ts"
import { applied, difference, plan, removal } from "./plan.ts"
import { attributes, elements, tokens, withAttribute, without } from "./source.ts"

const NAMED: Record<string, string> = { "&amp;": "&", "&lt;": "<", "&nbsp;": "\u00a0" }
const decode = (entity: string) => NAMED[entity] ?? entity
const shown = (source: string) =>
  plan(source, true, decode)
    .steps.map((step) => (step.kind === "run" ? step.shown : ""))
    .join("")

/** The same numbers each time, so that a failure can be looked at again. */
function numbers(seed: number): (below: number) => number {
  let state = seed
  return (below) => {
    state = (state * 1_103_515_245 + 12_345) % 2_147_483_648
    return Math.floor((state / 2_147_483_648) * below)
  }
}

const PIECES = ["a", "be ", " ", "\n  ", "&amp;", "&lt;", "&nbsp;", "&", "<", "<b>", "</b>", "<i class='x y'>", "</i>", "<em>", "</em>", "<br>", "<a href=x>", "</a>", "<!-- c -->", "\u{1f600}", "<img src=a>", "</p>", "<code>", "</code>"]
const some = (next: (below: number) => number) => Array.from({ length: next(12) + 1 }, () => PIECES[next(PIECES.length)]).join("")

test("tags are read as browsers do", () => {
  expect(attributes(`<a HREF=x/y b='1 "2' c d = "3">`)?.all.map(({ name, value }) => [name, value])).toEqual([["href", "x/y"], ["b", '1 "2'], ["c", null], ["d", "3"]])
  expect(tokens("1 < 2 <b>x</b><!-- <i> --><script>'<b>'</script>").map(({ kind }) => kind)).toEqual(["text", "start", "text", "end", "comment", "fixed"])
  expect(withAttribute("<a href=x class='b'>", "href", `"&`)).toBe(`<a href="&quot;&amp;" class='b'>`)
  expect(withAttribute("<img src=a />", "alt", "b")).toBe(`<img src=a alt="b" />`)
  expect(without("<a href=x class='b'>", "href")).toBe("<a class='b'>")
})

test("each letter on the screen has its place in the source", () => {
  const source = "a  &amp;\n <b>b</b> c"
  const [first] = plan(source, true, decode).steps
  expect(first).toMatchObject({ kind: "run", shown: "a & ", places: [0, 1, 3, 8, 10] })
  const next = numbers(7)
  for (let round = 0; round < 3000; round += 1) {
    const source = some(next)
    for (const step of plan(source, true, decode).steps) {
      if (step.kind !== "run") continue
      expect(step.places.length, source).toBe(step.shown.length + 1)
      expect([...step.places].sort((one, other) => one - other), source).toEqual(step.places)
    }
  }
})

test("removing words keeps every tag in a pair", () => {
  const next = numbers(11)
  const balance = (source: string) => tokens(source).reduce((sum, { kind, name }) => sum + (/^(br|img)$/.test(name) ? 0 : kind === "start" ? 1 : kind === "end" ? -1 : 0), 0)
  for (let round = 0; round < 3000; round += 1) {
    const source = some(next)
    const all = [next(source.length + 1), next(source.length + 1)].sort((one, other) => one - other)
    const places = [0, ...tokens(source).flatMap(({ from, to }) => [from, to])]
    const [from = 0, to = 0] = all.map((place) => places.reduce((best, one) => (one <= place ? one : best), 0))
    expect(balance(applied(source, removal(source, from, to))), `${source} ${from} ${to}`).toBe(balance(source))
  }
})

test("marks change no word, and can be taken away again", () => {
  const next = numbers(13)
  for (let round = 0; round < 3000; round += 1) {
    const words = ["one", "two ", "<b>three</b>", "<em>f<b>ou</b>r</em>", "&amp;", " ", "<a href=x>five</a>", "<strong>six</strong>"]
    const source = Array.from({ length: next(6) + 1 }, () => words[next(words.length)]).join("")
    const places = [0, ...tokens(source).filter(({ kind }) => kind === "text").flatMap(({ from, to }) => [from, to, from + next(to - from + 1)])].filter((place) => !/&[a-z]*$/.test(source.slice(0, place)))
    const [from = 0, to = 0] = [places[next(places.length)] ?? 0, places[next(places.length)] ?? 0].sort((one, other) => one - other)
    const mark = MARKS[next(MARKS.length)] ?? "bold"
    if (from === to) continue
    const marked = applied(source, add(source, from, to, mark))
    expect(shown(marked), source).toBe(shown(source))
    expect(has(marked, 0, marked.length, mark) || from > 0 || to < source.length, `${source} ${mark}`).toBe(true)
    const plainAgain = applied(marked, remove(marked, 0, marked.length, mark))
    expect(shown(plainAgain), marked).toBe(shown(source))
    expect(elements(plainAgain).some(({ name }) => (mark === "bold" ? /^(b|strong)$/ : mark === "italic" ? /^(em|i)$/ : new RegExp(`^${mark[0]}$`)).test(name)), marked).toBe(false)
  }
})

test("a link gets another address, or none", () => {
  const source = "see <a class=k href=old>this</a> now"
  expect(applied(source, link(source, 27, 27, "new"))).toBe('see <a class=k href="new">this</a> now')
  expect(applied(source, link(source, 27, 27, ""))).toBe("see this now")
  expect(applied("one two", link("one two", 4, 7, 'x"y'))).toBe('one <a href="x&quot;y">two</a>')
})

test("the smallest change is found next to the cursor", () => {
  expect(difference("aaa", "aaaa", 2)).toEqual({ from: 1, to: 1, insert: "a" })
  expect(difference("abc", "axc", 2)).toEqual({ from: 1, to: 2, insert: "x" })
  expect(difference("abc", "ac", 1)).toEqual({ from: 1, to: 2, insert: "" })
})
