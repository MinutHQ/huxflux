/** What this browser needs to reach a hub that it was paired with. */
export interface Access {
  relay: string
  /** The hub's address at the relay. */
  hub: string
  /** The hub's public key. */
  key: string
  /** This browser's own ID at the hub. */
  client: string
  token: string
  /** This browser's private key for this hub. */
  privateKey: Uint8Array<ArrayBuffer>
}

export interface SavedHub {
  key: string
  relay: string
  hub: string
  client: string
}

interface Row extends SavedHub {
  iv: Uint8Array<ArrayBuffer>
  /** The token and the private key. */
  sealed: ArrayBuffer
}

const HUBS = "hubs"
const LOCKS = "locks"
const LOCK = "main"

function result<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error ?? new Error("The browser's storage failed."))
  })
}

async function inStore<T>(
  name: typeof HUBS | typeof LOCKS,
  mode: IDBTransactionMode,
  work: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  const opening = indexedDB.open("huxflux-relay", 1)
  opening.onupgradeneeded = () => {
    opening.result.createObjectStore(HUBS, { keyPath: "key" })
    opening.result.createObjectStore(LOCKS)
  }
  const database = await result(opening)
  try {
    return await result(work(database.transaction(name, mode).objectStore(name)))
  } finally {
    database.close()
  }
}

/** The browser uses this key for us, but never gives it out. */
async function lock(): Promise<CryptoKey> {
  const find = () => inStore<CryptoKey | undefined>(LOCKS, "readonly", (store) => store.get(LOCK))
  const known = await find()
  if (known) return known
  const created = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"])
  // Another tab can be first. Then its key counts.
  await inStore(LOCKS, "readwrite", (store) => store.add(created, LOCK)).catch(() => undefined)
  const saved = await find()
  if (!saved) throw new Error("The browser's storage doesn't keep anything.")
  return saved
}

export async function save({ token, privateKey, ...open }: Access): Promise<void> {
  const secret = new TextEncoder().encode(JSON.stringify({ token, privateKey: [...privateKey] }))
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv }, await lock(), secret)
  const row: Row = { ...open, iv, sealed }
  await inStore(HUBS, "readwrite", (store) => store.put(row))
}

export async function load(key: string): Promise<Access | null> {
  const row = await inStore<Row | undefined>(HUBS, "readonly", (store) => store.get(key))
  if (!row) return null
  const { iv, sealed, ...open } = row
  const secret = await crypto.subtle.decrypt({ name: "AES-GCM", iv }, await lock(), sealed)
  const { token, privateKey } = JSON.parse(new TextDecoder().decode(secret)) as { token: string; privateKey: number[] }
  return { ...open, token, privateKey: new Uint8Array(privateKey) }
}

export async function saved(): Promise<SavedHub[]> {
  const rows = await inStore<Row[]>(HUBS, "readonly", (store) => store.getAll())
  return rows.map(({ key, relay, hub, client }) => ({ key, relay, hub, client }))
}

export async function remove(key: string): Promise<void> {
  await inStore(HUBS, "readwrite", (store) => store.delete(key))
}
