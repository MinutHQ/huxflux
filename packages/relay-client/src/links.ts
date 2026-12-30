const START = "huxflux://pair?"

/**
 * The address of a web page that pairs with the hub when it is opened.
 *
 * What is after `#` stays in the browser, so whoever serves the page never sees the link.
 */
export function pageLink(page: string, link: string): string {
  const address = new URL(page)
  address.hash = link
  return address.href
}

/** Returns the pairing link in the address of this page, and removes it from there. */
export function takeLink(
  location: Pick<Location, "hash" | "pathname" | "search"> = window.location,
  history: Pick<History, "state" | "replaceState"> = window.history,
): string | null {
  const text = location.hash.slice(1)
  // Some programs encode addresses once more when they open them.
  const link = /^huxflux%3a/i.test(text) ? decodeURIComponent(text) : text
  if (!link.startsWith(START)) return null
  history.replaceState(history.state, "", location.pathname + location.search)
  return link
}
