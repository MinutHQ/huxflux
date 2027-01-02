import { checkedFolder, checkedHosts } from "./addresses.ts"

/** What a page never gets, whatever the browser would otherwise ask the person. */
const NO_DEVICES = [
  "accelerometer", "bluetooth", "camera", "clipboard-read", "clipboard-write", "display-capture", "geolocation",
  "gyroscope", "hid", "local-fonts", "magnetometer", "microphone", "midi", "payment", "publickey-credentials-get",
  "screen-wake-lock", "serial", "usb",
].map((name) => `${name}=()`).join(", ")

export interface Place {
  /**
   * The full address of the folder with the files of this version, such as `https://view.example.com/s3cr3t/files/`.
   * Nothing else may be in it, because the page can read everything there.
   */
  folder: string
  /** Hosts that this person has allowed for this page. Never just those that the manifest asks for. */
  allowedHosts?: readonly string[]
}

const common = (policy: string[]): Record<string, string> => ({
  "content-security-policy": policy.join("; "),
  "permissions-policy": NO_DEVICES,
  "x-content-type-options": "nosniff",
  "x-dns-prefetch-control": "off",
  "referrer-policy": "no-referrer",
  "cache-control": "no-store",
})

/** For the page around it. `script` is the hash of its only script. */
export function outerHeaders(folder: string, script: string, embedder?: string): Record<string, string> {
  return common([
    "default-src 'none'",
    `script-src '${script}'`,
    "style-src 'unsafe-inline'",
    // Keeps the inner page from leaving. It could take something along in the address.
    `frame-src ${checkedFolder(folder)}`,
    "base-uri 'none'",
    "form-action 'none'",
    ...(embedder === undefined ? [] : [`frame-ancestors ${new URL(checkedFolder(embedder)).origin}`]),
    "sandbox allow-scripts",
  ])
}

/** For every file: a page may use its own files, what it makes itself and allowed hosts, and nothing else. */
export function fileHeaders({ folder, allowedHosts = [] }: Place): Record<string, string> {
  const hosts = checkedHosts(allowedHosts)
  const some = ["data:", "blob:", checkedFolder(folder), ...hosts].join(" ")
  return {
    ...common([
      "default-src 'none'",
      `script-src 'unsafe-inline' 'unsafe-eval' ${some}`,
      `style-src 'unsafe-inline' ${some}`,
      ...["img-src", "font-src", "media-src", "connect-src", "worker-src"].map((name) => `${name} ${some}`),
      "base-uri 'none'",
      "form-action 'none'",
      "webrtc 'block'",
      "sandbox allow-scripts",
    ]),
    // The only thing that stops WebRTC. Not on the outer page: Chrome 153 then crashes when the inner one uses WebRTC.
    "connection-allowlist": `(${["response-origin", ...hosts.map((host) => `"${host}"`)].join(" ")})`,
    // The page has no origin, so its own scripts and fonts count as someone else's.
    "access-control-allow-origin": "*",
  }
}

/** The `Content-Type` of a file. The manifest is a stranger's, so anything unusual becomes a download. */
export function contentType(type: string): string {
  if (!/^[a-z0-9][a-z0-9.+-]*\/[a-z0-9][a-z0-9.+-]*$/i.test(type)) return "application/octet-stream"
  const isText = /^text\/|^image\/svg\+xml$|^application\/(?:json|xml)$/i.test(type)
  return isText ? `${type}; charset=utf-8` : type
}
