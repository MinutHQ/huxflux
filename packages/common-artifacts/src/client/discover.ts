import { ArtifactError } from "../errors.ts"
import type { Limits } from "../limits.ts"
import { apiAddress, entered } from "./address.ts"
import { ConnectionError } from "./errors.ts"
import { described, type Fetch } from "./exchange.ts"
import { Reader } from "./untrusted.ts"

/** What a server says about itself. Plain data, so you can save it. */
export interface Home {
  /** As the person entered it, without a path. */
  address: string
  /** Chosen by the server, so always show `address` too. */
  name: string
  api: string
  /** `push`, `comments`, `data`, `public`, and others. */
  features: string[]
  auth: ("oauth" | "token")[]
  limits: Limits
}

const DEFAULTS: Required<Limits> = {
  fileBytes: 50 << 20, versionBytes: 50 << 20, files: 500, manifestBytes: 1 << 20, recordBytes: 1 << 16, records: 10_000,
}

function limitsOf(description: Reader): Limits {
  if (!description.has("limits")) return DEFAULTS
  const limits = description.inner("limits")
  const read = (name: keyof Limits) => {
    const value = limits.value(name)
    return typeof value === "number" && value > 0 ? value : DEFAULTS[name]
  }
  return {
    fileBytes: read("fileBytes"), versionBytes: read("versionBytes"),
    files: read("files"), manifestBytes: read("manifestBytes"),
    recordBytes: read("recordBytes"), records: read("records"),
  }
}

/** Finds the home at an address that a person has entered. Asks without a token. */
export async function discover(address: string, { fetch }: { fetch: Fetch }): Promise<Home> {
  const server = entered(address)
  const found = await described(fetch, new URL("/.well-known/common-artifacts", server))
  if (found === null) throw new ConnectionError("wrong_answer", `${server.host} doesn't offer artifacts.`)
  const description = new Reader(found, server, "description")
  const versions = description.value("versions")
  if (!Array.isArray(versions) || !versions.includes(1)) {
    throw new ArtifactError("invalid", `${server.host} speaks another version of the protocol.`)
  }
  const auth = description.texts("auth")
  return {
    address: server.origin,
    name: description.has("name") ? description.text("name", 200) : server.host,
    api: apiAddress(server, description.text("api")).href,
    features: description.texts("features"),
    auth: (["oauth", "token"] as const).filter((way) => auth.includes(way)),
    limits: limitsOf(description),
  }
}
