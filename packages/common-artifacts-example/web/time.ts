const words = new Intl.RelativeTimeFormat("en", { numeric: "auto", style: "short" })

export function timeOf(date: string): string {
  const seconds = Math.round((Date.now() - Date.parse(date)) / 1000)
  if (seconds < 45) return "just now"
  if (seconds < 3600) return words.format(-Math.max(Math.round(seconds / 60), 1), "minute")
  if (seconds < 86_400) return words.format(-Math.round(seconds / 3600), "hour")
  return words.format(-Math.round(seconds / 86_400), "day")
}
