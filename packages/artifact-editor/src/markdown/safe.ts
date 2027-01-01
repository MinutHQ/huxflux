const SAFE = /^(https?:|mailto:|tel:)/i
const HAS_SCHEME = /^[a-z][a-z0-9+.-]*:/i

/** The address if it can be opened or written into a document, and `null` for one that could run something. */
export function safeUrl(url: string): string | null {
  // Browsers leave control characters out, so `java\nscript:` is one too.
  const clean = url.trim().replace(/\p{Cc}/gu, "").replaceAll(" ", "%20")
  if (clean === "" || (HAS_SCHEME.test(clean) && !SAFE.test(clean))) return null
  return clean
}

/** As it has to be written between the brackets of a link. */
export function linkTarget(url: string): string {
  return /[()<>\s]/.test(url) ? `<${url.replace(/[<>]/g, encodeURIComponent)}>` : url
}

/** Without the characters that the hub refuses. */
export function cleanText(text: string): string {
  return text.replaceAll("\0", "").replace(/\p{Surrogate}/gu, "\ufffd")
}
