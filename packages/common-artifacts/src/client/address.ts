import { ConnectionError } from "./errors.ts"

const refuse = (text: string) => new ConnectionError("bad_address", text)

function parsed(text: string, base?: URL): URL {
  try {
    return new URL(text, base)
  } catch {
    throw refuse("This is not the address of a server.")
  }
}

const isIpv4 = (host: string) => /^\d+\.\d+\.\d+\.\d+$/.test(host)

/** Whether this server is on the person's own computer. */
export function isLocal({ hostname }: URL): boolean {
  return hostname.replace(/\.$/, "") === "localhost" || hostname === "[::1]" || (isIpv4(hostname) && hostname.startsWith("127."))
}

function check(address: URL, mayBeLocal: boolean): URL {
  if (address.username !== "" || address.password !== "") throw refuse("This is not the address of a server.")
  if (isLocal(address)) {
    if (mayBeLocal && /^https?:$/.test(address.protocol)) return address
    throw refuse("This address is in a private network.")
  }
  if (address.protocol !== "https:") throw refuse("The address has to start with https://.")
  const { hostname } = address
  const ip = hostname.startsWith("[") ? hostname.slice(1, -1) : isIpv4(hostname) ? hostname : null
  if (ip !== null && !isPublicAddress(ip)) throw refuse("This address is in a private network.")
  return address
}

/** The address of a server as a person entered it. Only this one may be on their own computer. */
export function entered(text: string): URL {
  const trimmed = text.trim()
  const { origin } = check(parsed(trimmed.includes("://") ? trimmed : `https://${trimmed}`), true)
  return new URL(origin)
}

/** Where the API is, from the server's description. `api` can be a path. Ends with `/`. */
export function apiAddress(server: URL, api: string): URL {
  const address = check(parsed(api, server), true)
  if (address.origin !== server.origin) throw refuse("The server names an address that isn't its own.")
  return new URL(address.pathname.replace(/\/*$/, "/"), server)
}

/** Another address that a server names, such as its file storage. It never gets the token for the server. */
export const elsewhere = (server: URL, address: string): URL => check(parsed(address, server), isLocal(server))

function isPublicIpv4(ip: string): boolean {
  const [a = 0, b = 0, c = 0] = ip.split(".").map(Number)
  if ([0, 10, 127].includes(a) || a >= 224) return false
  if ((a === 100 && b >= 64 && b < 128) || (a === 172 && b >= 16 && b < 32) || (a === 198 && (b === 18 || b === 19))) return false
  const network = `${a}.${b}`
  if (["169.254", "192.168"].includes(network)) return false
  return !["192.0.0", "192.0.2", "192.88.99", "198.51.100", "203.0.113"].includes(`${network}.${c}`)
}

/** The eight parts of an IPv6 address. */
function partsOf(ip: string): number[] | null {
  try {
    const [start = "", end] = new URL(`http://[${ip.replace(/%.*$/, "")}]`).hostname.slice(1, -1).split("::")
    const read = (text: string) => (text === "" ? [] : text.split(":").map((part) => parseInt(part, 16)))
    const [first, last] = [read(start), read(end ?? "")]
    return [...first, ...Array<number>(8 - first.length - last.length).fill(0), ...last]
  } catch {
    return null
  }
}

/**
 * Whether an IP address can belong to a server on the internet. A name can lead anywhere, so a server that connects
 * for its users has to check this with what the name leads to, at the moment of connecting.
 */
export function isPublicAddress(ip: string): boolean {
  if (isIpv4(ip)) return isPublicIpv4(ip)
  const parts = partsOf(ip)
  if (!parts) return false
  const [a = 0, b = 0, c = 0] = parts
  const inner = (high = 0, low = 0) => isPublicIpv4([high >> 8, high & 255, low >> 8, low & 255].join("."))
  // An IPv4 address inside of an IPv6 one, also as networks without IPv4 write it.
  const start = parts.slice(0, 6).join()
  if (start === "0,0,0,0,0,65535" || start === `${0x64},${0xff9b},0,0,0,0`) return inner(parts[6], parts[7])
  if (a === 0x2002) return inner(b, c)
  // Tunnels, documentation and tests.
  if ((a === 0x2001 && (b < 0x200 || b === 0xdb8)) || (a === 0x3fff && b < 0x1000)) return false
  return (a & 0xe000) === 0x2000
}
