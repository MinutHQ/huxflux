import { ArtifactError } from "../errors.ts"

const NAME = /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)*[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/
const MOST_HOSTS = 50

const refuse = (text: string): never => {
  throw new ArtifactError("invalid", text)
}

/**
 * The address of a folder, as it can be written into a security header. A header would take a `;` or `,` in it as the
 * start of another rule, so only plain letters are allowed, and nothing is repaired.
 */
export function checkedFolder(address: string): string {
  const url = URL.canParse(address) ? new URL(address) : refuse("The folder of a page needs a full address.")
  const isHere = url.hostname === "localhost" || url.hostname === "127.0.0.1"
  if (url.protocol !== "https:" && !(url.protocol === "http:" && isHere)) refuse("The folder of a page needs https.")
  // Security headers can't name an address of IPv6.
  if (!NAME.test(url.hostname)) refuse("The folder of a page needs a host with a name or an IPv4 address.")
  if (!url.pathname.endsWith("/")) refuse("The address of a page's folder has to end with a slash.")
  if (!/^[A-Za-z0-9/_.~-]*$/.test(url.pathname)) {
    refuse("The folder of a page can only have the letters A to Z, digits and /_.~- in its address.")
  }
  // Something was left out or written in another way, such as a password, a query, or `..`.
  if (address !== `${url.origin}${url.pathname}`) refuse("The folder of a page has an address that isn't plain.")
  return address
}

/** Hosts that a page may reach, as origins. Only takes names on the internet, with a port if needed. */
export function checkedHosts(hosts: readonly string[]): string[] {
  if (hosts.length > MOST_HOSTS) refuse(`A page can reach at most ${MOST_HOSTS} hosts.`)
  return hosts.map((host) => {
    const [name = "", port, ...more] = host.split(":")
    const isPort = port === undefined || (/^[1-9]\d{0,4}$/.test(port) && Number(port) < 65536)
    // The last part of a name on the internet is never a number, which also keeps out addresses such as 10.0.0.1.
    const isName = NAME.test(name) && name.length <= 253 && /\.[a-z][a-z0-9-]*$/.test(name)
    const isLocal = /\.(?:local|localhost|internal|lan|home|intranet|corp)$|\.home\.arpa$/.test(name)
    if (more.length > 0 || !isPort || !isName || isLocal) {
      refuse(`"${host.slice(0, 100)}" isn't a host that a page can reach. Use a name such as api.example.com.`)
    }
    return `https://${host}`
  })
}

/** A path as part of an address. It then needs no escaping in HTML either. */
export const encodedPath = (path: string): string =>
  path.split("/").map((part) => encodeURIComponent(part).replace(/[!'()*]/g, escaped)).join("/")

const escaped = (letter: string) => `%${letter.charCodeAt(0).toString(16).toUpperCase()}`
