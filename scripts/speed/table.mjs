// Turns the results of all rounds into a table: the median, and the range in brackets.

import { middle } from "./system.mjs"

/** Every number in a result by its path, such as `idle_mb.all`. */
function* numbers(values, path = "") {
  for (const [name, value] of Object.entries(values)) {
    const place = path ? `${path}.${name}` : name
    if (typeof value === "number") yield [place, value]
    else if (value) yield* numbers(value, place)
  }
}

export function summary(results) {
  const rows = new Map()
  for (const { test, server, values } of results.filter((result) => result.values)) {
    for (const [name, value] of numbers(values)) {
      const key = `${test} ${name}`
      const row = rows.get(key) ?? rows.set(key, {}).get(key)
      ;(row[server] ??= []).push(value)
    }
  }
  return rows
}

function shown(all) {
  if (!all) return ""
  const text = (number) => (number >= 100 ? number.toFixed(0) : number >= 10 ? number.toFixed(1) : number.toFixed(2))
  return `${text(middle(all))} (${text(Math.min(...all))}–${text(Math.max(...all))})`
}

export function table(results) {
  const servers = ["today", "before", "new"].filter((name) => results.some(({ server }) => server === name))
  const row = (cells) => `| ${cells.join(" | ")} |`
  const lines = [row(["test", ...servers]), row(["---", ...servers.map(() => "---")])]
  for (const [name, values] of summary(results)) lines.push(row([name, ...servers.map((server) => shown(values[server]))]))
  const failed = results.filter((result) => result.error)
  lines.push("", `${results.length} runs, ${failed.length} failed.`)
  for (const { round, test, server, error } of failed) lines.push(`- Round ${round}, ${test}, ${server}: ${error.split("\n")[0]}`)
  return lines.join("\n")
}
