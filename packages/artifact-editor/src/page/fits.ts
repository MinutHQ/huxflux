const TEXT = new Set("p h1 h2 h3 h4 h5 h6 pre a button span label strong em b i small code summary figcaption caption legend dt".split(" "))
/** What belongs only into some others. */
const INTO: Record<string, string[]> = {
  li: ["ul", "ol", "menu"],
  dt: ["dl"],
  dd: ["dl"],
  tr: ["table", "tbody", "thead", "tfoot"],
  td: ["tr"],
  th: ["tr"],
  tbody: ["table"],
  thead: ["table"],
  tfoot: ["table"],
  caption: ["table"],
  colgroup: ["table"],
  col: ["colgroup"],
  summary: ["details"],
  legend: ["fieldset"],
  figcaption: ["figure"],
  option: ["select", "optgroup"],
}
const ONLY = new Set(Object.values(INTO).flat().filter((name) => !["details", "fieldset", "figure"].includes(name)))

/** Whether a browser leaves an element in another one where it is. */
export function fits(name: string, parent: string): boolean {
  const wanted = INTO[name]
  if (wanted) return wanted.includes(parent)
  return !ONLY.has(parent) && !TEXT.has(parent)
}

/** What a new line makes: another one of the same, or only a line break in it. */
export const canSplit = (name: string): boolean => /^(p|h[1-6]|li|dt|dd|div)$/.test(name)

export const isHeading = (name: string): boolean => /^h[1-6]$/.test(name)

/** An element without an end tag ends where one of these begins. */
const ENDED_BY: Record<string, RegExp> = {
  p: /^(address|article|aside|blockquote|center|details|dialog|dir|div|dl|fieldset|figcaption|figure|footer|form|h[1-6]|header|hr|main|menu|nav|ol|p|pre|section|table|ul|summary)$/,
  li: /^li$/,
  dt: /^d[dt]$/,
  dd: /^d[dt]$/,
  tr: /^(tr|tbody|tfoot|thead)$/,
  td: /^(t[dhr]|tbody|tfoot|thead)$/,
  th: /^(t[dhr]|tbody|tfoot|thead)$/,
  thead: /^(tbody|tfoot)$/,
  tbody: /^(tbody|tfoot)$/,
}

export const endsItself = (name: string, next: string): boolean => ENDED_BY[name]?.test(next) ?? false
