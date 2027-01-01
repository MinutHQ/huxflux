import type { Person } from "./messages"

/** Dark enough for white letters on them, and far enough apart for most people who see few colours. */
const COLORS = ["#1565c0", "#b3261e", "#2e7d32", "#7b1fa2", "#a04500", "#00697a", "#ad1457", "#4a5568"] as const

export function colorOf(editor: string): string {
  const number = Number(BigInt.asUintN(32, BigInt(/^\d+$/.test(editor) ? editor : 0)))
  return COLORS[number % COLORS.length] ?? COLORS[0]
}

/** An agent is never shown as the person that it works for. */
export function nameOf({ by, device }: Person): string {
  const name = by.agent ? by.agent.name : by.person?.name
  return [name, device].filter(Boolean).join(" · ") || "Somebody"
}
