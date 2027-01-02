// Connects Chrome with Huxflux on this computer. Chrome starts the program at the other end itself, and only for this
// extension. Both sides prove that they know the same secret before anything else is said.

import { closeLeft } from './page.js'
import { Workers } from './workers.js'

const PROGRAM = 'com.huxflux.chrome'
const workers = new Workers()

let port = null
/** What the popup shows: `off`, `connecting`, `code_needed`, `connected` or `not_installed`. */
let state = 'off'
/** Typed by the user, for the first time only. */
let code = null
/** The secret and the numbers of this connection, until Huxflux has proved itself. */
let greeting = null

const hex = (bytes) => Array.from(new Uint8Array(bytes), (byte) => byte.toString(16).padStart(2, '0')).join('')

async function prove(secret, words) {
  const bytes = new TextEncoder()
  const how = { name: 'HMAC', hash: 'SHA-256' }
  const key = await crypto.subtle.importKey('raw', bytes.encode(secret), how, false, ['sign'])
  return hex(await crypto.subtle.sign('HMAC', key, bytes.encode(words.join('\n'))))
}

function connect() {
  if (port) return
  state = 'connecting'
  const opened = chrome.runtime.connectNative(PROGRAM)
  port = opened
  // One after another, so that nothing is done before the other side has proved itself.
  let last = Promise.resolve()
  opened.onMessage.addListener((message) => {
    last = last.then(() => port === opened && heard(message)).catch(() => ended(opened))
  })
  opened.onDisconnect.addListener(() => {
    // Chrome wants this to be read. It says that the program is missing, for example.
    void chrome.runtime.lastError
    ended(opened)
  })
}

function ended(opened) {
  if (port !== opened) return
  port = greeting = null
  state = 'not_installed'
  opened.disconnect()
  workers.endAll()
}

async function answer(to, { id, ...wanted }) {
  const done = await workers.run(wanted)
  // Fails if Huxflux has left meanwhile.
  try {
    to.postMessage({ type: 'done', id, ...done })
  } catch {}
}

async function heard(message) {
  if (message.type === 'hello') {
    state = 'connecting'
    workers.endAll()
    const { key } = await chrome.storage.local.get('key')
    const secret = code ?? key
    if (!secret) {
      state = 'code_needed'
      return
    }
    const nonce = hex(crypto.getRandomValues(new Uint8Array(32)))
    greeting = { secret, words: [nonce, message.nonce] }
    const proof = await prove(secret, ['extension', message.nonce, nonce])
    port?.postMessage({ type: 'hello', nonce, proof, pairs: code !== null })
  } else if (message.type === 'proof' && greeting) {
    const { secret, words } = greeting
    greeting = null
    if (message.proof !== (await prove(secret, ['runner', ...words]))) throw new Error('not Huxflux')
    if (message.key) await chrome.storage.local.set({ key: message.key })
    code = null
    state = 'connected'
  } else if (message.type === 'refused' || message.type === 'gone') {
    greeting = null
    code = null
    workers.endAll()
    state = message.type === 'refused' ? 'code_needed' : 'connecting'
  } else if (message.type === 'do' && state === 'connected') {
    // Without waiting, because other workers have commands too.
    answer(port, message)
  } else if (message.type === 'end' && state === 'connected') {
    await workers.end(message.worker, message.program)
  }
}

const asked = {
  connect: start,
  state: () => ({ state, workers: workers.shown() }),
  pair: ({ code: typed }) => {
    code = String(typed).toUpperCase().replace(/[^A-Z2-7]/g, '')
    port?.disconnect()
    port = greeting = null
    connect()
  },
  stop: ({ worker }) => workers.stop(worker),
  resume: ({ worker }) => workers.resume(worker),
  take: ({ worker }) => workers.take(worker, true),
  leave: ({ worker }) => workers.take(worker, false),
}

// Only our own popup gets here: nothing in the manifest lets a page or another extension send something.
chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (sender.id !== chrome.runtime.id || !sender.url?.startsWith(chrome.runtime.getURL(''))) return false
  const ask = Object.hasOwn(asked, message.ask) ? asked[message.ask] : () => null
  Promise.resolve(ask(message)).then((answer) => reply(answer ?? null))
  return true
})

/** Without a pairing, nothing is started. */
async function start() {
  const { key } = await chrome.storage.local.get('key')
  if (key) connect()
}
// Without a listener, Chrome wouldn't start this when it starts.
chrome.runtime.onStartup.addListener(() => {})
closeLeft().then(start)
