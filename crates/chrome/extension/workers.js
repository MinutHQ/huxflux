// Which worker has which tab, and what the user said about it. Each worker has at most one tab, in a window of its own.

import { Page, Refused } from './page.js'

/** These do nothing on a page that the user has changed. */
const ONLY_LOOK = ['errors', 'look', 'open', 'screenshot', 'size', 'wait']

const WAS_USED = 'The user had control of this tab, so the page can be different. You have it again.'
const STOPPED = {
  code: 'stopped_by_user',
  message: 'The user has stopped you in their Chrome. Go on without it, or ask them.',
}
const TAKEN = {
  code: 'used_by_user',
  message: 'The user is using this tab now. Do something else, or look again later.',
}

export class Workers {
  /** By the ID of the worker: `{ name, program, page, isTaken, wasUsed, isStopped, last }`. */
  #all = new Map()

  constructor() {
    chrome.debugger.onEvent.addListener((source, method, params) => this.#of(source)?.page.heard(method, params))
    chrome.debugger.onDetach.addListener((source, reason) => {
      const worker = this.#of(source)
      if (!worker) return
      worker.page.lost()
      worker.page = null
      // Chrome's own bar says "Cancel", which ends it for all tabs.
      if (reason === 'canceled_by_user') worker.isStopped = true
    })
  }

  #of({ tabId, sessionId }) {
    if (sessionId) return undefined
    return [...this.#all.values()].find((worker) => worker.page && worker.page.tab === tabId)
  }

  /** One command at a time for each worker, because the runner waits for each answer. */
  async run({ worker: id, program, name, what, values, sites, patience }) {
    const worker = this.#all.get(id) ?? { page: null, isTaken: false, wasUsed: false, isStopped: false }
    this.#all.set(id, worker)
    worker.name = name
    worker.program = program
    try {
      if (worker.isStopped) return { error: STOPPED }
      if (worker.isTaken) return { error: TAKEN }
      const { wasUsed } = worker
      worker.wasUsed = false
      if (wasUsed && !ONLY_LOOK.includes(what)) {
        throw new Refused('browser_was_used', `${WAS_USED} This was not done. Run \`hux browser look\` first.`)
      }
      if (!worker.page) {
        if (what !== 'open') {
          throw new Refused('no_page', 'No page is open. Start with `hux browser open <address>`.')
        }
        const page = await Page.open()
        if (worker.isStopped || this.#all.get(id) !== worker) {
          await page.close(false)
          throw new Refused('browser_ended', 'This was stopped.')
        }
        worker.page = page
      }
      worker.last = what
      const { page } = worker
      const answer = await page.run(what, values, sites, patience)
      // Whatever it saw is the user's if they came in between.
      if (worker.isStopped) return { error: STOPPED }
      if (worker.isTaken) return { error: TAKEN }
      return wasUsed ? { ...answer, text: `${WAS_USED}\n${answer.text ?? ''}` } : answer
    } catch (error) {
      if (worker.isStopped) return { error: STOPPED }
      if (worker.isTaken) return { error: TAKEN }
      if (error.code === 'page_hangs') {
        const { page } = worker
        worker.page = null
        await page?.close(false)
      }
      if (error instanceof Refused) return { error: { code: error.code, message: error.message } }
      return { error: { code: 'browser_command', message: String(error?.message ?? error) } }
    }
  }

  /** The worker has ended. What the user took or stopped is theirs now, and stays open. */
  async end(id, program) {
    const worker = this.#all.get(id)
    // Its next program can have started already.
    if (!worker || worker.program !== program) return
    if (!worker.isStopped) this.#all.delete(id)
    const { page, isTaken } = worker
    worker.page = null
    await page?.close(isTaken)
  }

  endAll() {
    for (const [id, { program }] of [...this.#all]) this.end(id, program)
  }

  shown() {
    const shown = ([id, { name, page, isTaken, isStopped, last }]) => {
      return { id, name, isTaken, isStopped, last, isOpen: page !== null }
    }
    return [...this.#all].map(shown).filter((worker) => worker.isOpen || worker.isStopped)
  }

  /** At once: what the worker still waits for fails. */
  async stop(id) {
    const worker = this.#all.get(id)
    if (!worker) return
    worker.isStopped = true
    const { page } = worker
    worker.page = null
    await page?.close(true)
  }

  resume(id) {
    this.#all.delete(id)
  }

  async take(id, isTaken) {
    const worker = this.#all.get(id)
    if (!worker?.page) return
    if (isTaken === worker.isTaken) return
    worker.wasUsed = true
    if (isTaken) {
      worker.isTaken = true
      await worker.page.letGo()
      return
    }
    try {
      await worker.page.hold()
    } catch {
      // Such as a page of Chrome itself, which no extension may control. The worker can open another one.
      const { page } = worker
      worker.page = null
      await page.close(true)
    }
    worker.isTaken = false
  }
}
