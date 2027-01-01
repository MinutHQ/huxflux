// One tab that this extension opened, and everything that can be done with it. Chrome's permission to control tabs is
// for all of them, so the limits are here: nothing takes the number of a tab from outside, and every site has to be one
// that the user has allowed.

import { asText } from './look.js'
import { keyOf } from './keys.js'

/** An error for the worker, with a code for the runner. */
export class Refused extends Error {
  constructor(code, message) {
    super(message)
    this.code = code
  }
}

const LOADING = 15_000
const WAITING = 20_000
const MOST_MESSAGES = 50

const sleep = (time) => new Promise((done) => setTimeout(done, time))

/** Of a web page, or nothing. A page without an address of its own belongs to the site that made it. */
function siteOf(address) {
  try {
    const { protocol, origin } = new URL(address)
    return ['http:', 'https:'].includes(protocol) ? origin : null
  } catch {
    return null
  }
}

/** Chrome keeps these until it ends, so tabs are also closed if this extension had to start again. */
async function remember(change) {
  const { tabs = [] } = await chrome.storage.session.get('tabs')
  await chrome.storage.session.set({ tabs: change(tabs) })
}

export async function closeLeft() {
  const { tabs = [] } = await chrome.storage.session.get('tabs')
  await chrome.storage.session.set({ tabs: [] })
  for (const tab of tabs) await chrome.tabs.remove(tab).catch(() => {})
}

export class Page {
  #sites = []
  #frame = null
  /** Frames inside of the page. Any other that loads something counts as the page itself. */
  #inner = new Set()
  #world = null
  /** What a page on this site asks, until somebody answers. */
  #dialog = null
  #whenAsked = []
  #isLoading = false
  /** What the worker should know with the next answer. */
  #notes = new Set()
  #messages = []
  /** From the numbers of `look` to elements of this document. */
  #elements = new Map()
  #isOurs = false

  constructor(tab) {
    this.tab = tab
  }

  static async open() {
    // In the background, because the user is doing something else.
    const made = await chrome.windows.create({ url: 'about:blank', focused: false, width: 1280, height: 900 })
    const page = new Page(made.tabs[0].id)
    await remember((tabs) => [...tabs, page.tab])
    try {
      await page.hold()
      return page
    } catch (error) {
      await page.close(false)
      throw error
    }
  }

  /** From here on the worker can use it, and Chrome says so in every window. */
  async hold() {
    await chrome.debugger.attach({ tabId: this.tab }, '1.3')
    this.#isOurs = true
    this.#dialog = this.#world = null
    this.#elements.clear()
    const { frameTree } = await this.#send('Page.getFrameTree')
    this.#frame = frameTree.frame.id
    const inner = (tree) => (tree.childFrames ?? []).flatMap((child) => [child.frame.id, ...inner(child)])
    this.#inner = new Set(inner(frameTree))
    await this.#send('Page.enable')
    await this.#send('DOM.enable')
    await this.#send('Runtime.enable')
    await this.#send('Log.enable')
    await this.#send('Network.enable')
    // Otherwise a site could answer from its own storage, and nothing would come by here.
    await this.#send('Network.setBypassServiceWorker', { bypass: true })
    // The window stays behind, so that what the user types never lands in it. The page works as if it was in front.
    await this.#send('Emulation.setFocusEmulationEnabled', { enabled: true })
    // The files of the user are theirs to choose.
    await this.#send('Page.setInterceptFileChooserDialog', { enabled: true })
    const patterns = ['Request', 'Response'].map((requestStage) => ({ resourceType: 'Document', requestStage }))
    await this.#send('Fetch.enable', { patterns })
    await this.#badge('AI')
  }

  /** The user has it to themselves: nothing is seen, held up or changed until `hold`. */
  async letGo() {
    this.lost()
    await remember((tabs) => tabs.filter((tab) => tab !== this.tab))
    await chrome.debugger.detach({ tabId: this.tab }).catch(() => {})
    await this.#badge('')
  }

  #send(method, params) {
    if (!this.#isOurs) throw new Refused('browser_ended', 'The tab is gone. Open the page again.')
    return chrome.debugger.sendCommand({ tabId: this.tab }, method, params)
  }

  /** On the button of this extension, while the tab is in front. */
  async #badge(text) {
    await chrome.action.setBadgeText({ tabId: this.tab, text }).catch(() => {})
  }

  /** Chrome has taken it away, or the user has closed it. */
  lost() {
    this.#isOurs = false
    this.#asked()
  }

  async close(isKept) {
    await this.letGo()
    if (!isKept) await chrome.tabs.remove(this.tab).catch(() => {})
  }

  heard(method, params) {
    const isMain = !this.#inner.has(params?.frameId)
    switch (method) {
      case 'Page.frameAttached':
        this.#inner.add(params.frameId)
        break
      case 'Fetch.requestPaused':
        this.#decide(params, isMain).catch(() => {})
        break
      case 'Page.frameStartedLoading':
        if (isMain) this.#isLoading = true
        break
      case 'Page.frameStoppedLoading':
        if (isMain) this.#isLoading = false
        break
      case 'Page.frameNavigated':
        if (params.frame.id === this.#frame) {
          this.#world = null
          this.#elements.clear()
        }
        break
      case 'Page.javascriptDialogOpening':
        this.#dialog = params
        this.#asked()
        break
      case 'Page.javascriptDialogClosed':
        this.#dialog = null
        break
      case 'Page.windowOpen':
        this.#notes.add(
          `The page opened ${params.url || 'a window'} in a tab that only the user can use. To go there, open the address.`,
        )
        break
      case 'Page.fileChooserOpened':
        this.#notes.add('The page asks for a file. Only the user can choose one.')
        break
      case 'Page.downloadWillBegin':
        this.#notes.add('A download has started. It goes where the user keeps downloads, and you can\'t read it.')
        break
      case 'Runtime.consoleAPICalled':
        this.#keep(params.type, params.args.map((arg) => arg.value ?? arg.description ?? '').join(' '))
        break
      case 'Runtime.exceptionThrown':
        this.#keep('error', params.exceptionDetails.exception?.description ?? params.exceptionDetails.text)
        break
      case 'Log.entryAdded':
        this.#keep(params.entry.level, `${params.entry.text} ${params.entry.url ?? ''}`)
        break
    }
  }

  #asked() {
    for (const told of this.#whenAsked.splice(0)) told()
  }

  #keep(kind, text) {
    this.#messages.push(`[${kind}] ${text.slice(0, 500)}`)
    this.#messages.splice(0, this.#messages.length - MOST_MESSAGES)
  }

  /** Before the request leaves, so that a site that isn't allowed hears nothing. */
  async #decide({ requestId, request, responseHeaders, responseStatusCode }, isMain) {
    const fail = () => this.#send('Fetch.failRequest', { requestId, errorReason: 'Aborted' })
    const site = siteOf(request.url)
    if (isMain && !this.#sites.includes(site)) {
      this.#notes.add(this.#notAllowed(site))
      return fail()
    }
    const has = (name, start) => {
      const named = ({ name: found, value }) => found.toLowerCase() === name && value.trim().toLowerCase().startsWith(start)
      return responseHeaders?.some(named)
    }
    if (responseStatusCode && has('content-disposition', 'attachment')) {
      this.#notes.add('This is a download. Only the user can download files.')
      return fail()
    }
    return this.#send('Fetch.continueRequest', { requestId })
  }

  #notAllowed(site) {
    return site
      ? `The page leads to ${site}, where you may not go yet. Nothing was sent there. To ask the user, run \`hux browser open ${site}\`.`
      : 'The page leads to something that is no web page. Nothing was opened.'
  }

  /** Where the tab really is, whatever led there. */
  async #check() {
    const { frameTree } = await this.#send('Page.getFrameTree')
    const { id, url, securityOrigin } = frameTree.frame
    this.#frame = id
    const site = url === 'about:blank' ? siteOf(securityOrigin) : siteOf(url)
    const isAllowed = this.#sites.includes(site) || (url === 'about:blank' && !site)
    if (!isAllowed) {
      const where = site ? `The tab is at ${site} now, where you may not be.` : 'The tab shows no web page now.'
      throw new Refused('site_not_allowed', `${where} Open another address, or ask the user for this one.`)
    }
  }

  /** Ends after `patience` milliseconds, whatever the page does. */
  async run(what, values, sites, patience) {
    this.#sites = sites
    let timer
    const late = new Promise((_, fail) => {
      const text = 'The page took too long, so its tab was closed. Open it again.'
      timer = setTimeout(() => fail(new Refused('page_hangs', text)), patience)
    })
    const doing = this.#run(what, values)
    doing.catch(() => {})
    return Promise.race([doing, late]).finally(() => clearTimeout(timer))
  }

  async #run(what, values) {
    const act = Object.hasOwn(actions, what) ? actions[what] : null
    if (!act) throw new Refused('browser_command', `This doesn't work in the user's Chrome.`)
    if (this.#dialog && !['accept', 'dismiss'].includes(what)) throw this.#asking()
    if (!['open', 'accept', 'dismiss'].includes(what)) await this.#check()
    // A command that leads to a dialog only ends when somebody has answered it.
    const asked = new Promise((told) => (this.#whenAsked = [told]))
    const doing = act(this, ...values)
    doing.catch(() => {})
    const answer = (await Promise.race([doing, asked])) ?? {}
    if (!this.#isOurs) throw new Refused('browser_ended', 'The tab was closed. Open the page again.')
    if (this.#dialog) throw this.#asking()
    await this.#check()
    const notes = [...this.#notes].join('\n')
    this.#notes.clear()
    return notes ? { ...answer, text: [answer.text, notes].filter(Boolean).join('\n') } : answer
  }

  #asking() {
    const { type, message } = this.#dialog
    return new Refused('dialog_open', `The page asks (${type}): ${message.slice(0, 1000)}\nAnswer with \`hux browser accept\` or \`dismiss\`.`)
  }

  /** Has to start soon, or nothing is loading. */
  async #loaded() {
    await sleep(150)
    const end = Date.now() + LOADING
    while (this.#isLoading && Date.now() < end) await sleep(50)
  }

  /** In a world of its own, so that the page can't change what these functions do. */
  async #own() {
    if (this.#world === null) {
      const params = { frameId: this.#frame, worldName: 'huxflux' }
      this.#world = (await this.#send('Page.createIsolatedWorld', params)).executionContextId
    }
    return this.#world
  }

  async #ask(task, ...args) {
    const executionContextId = await this.#own()
    const { object } = await this.#send('DOM.resolveNode', { nodeId: (await this.#send('DOM.getDocument', { depth: 0 })).root.nodeId, executionContextId })
    return this.#callOn(object.objectId, task, args)
  }

  async #callOn(objectId, task, args) {
    const called = await this.#send('Runtime.callFunctionOn', {
      objectId,
      functionDeclaration: task.toString(),
      arguments: args.map((value) => ({ value })),
      returnByValue: true,
      userGesture: false,
    })
    if (called.exceptionDetails) throw new Refused('browser_command', 'This element can\'t be used like this.')
    return called.result.value
  }

  async #element(number, task, ...args) {
    const backendNodeId = this.#elements.get(Number(number))
    const missing = new Refused('browser_command', `There is no e${number} on the page now. Look again.`)
    if (!backendNodeId) throw missing
    const executionContextId = await this.#own()
    const found = await this.#send('DOM.resolveNode', { backendNodeId, executionContextId }).catch(() => null)
    if (!found) throw missing
    return this.#callOn(found.object.objectId, task, args)
  }

  async open(address) {
    if (!this.#sites.includes(siteOf(address))) throw new Refused('site_not_allowed', this.#notAllowed(siteOf(address)))
    const { errorText } = await this.#send('Page.navigate', { url: address })
    if (errorText && errorText !== 'net::ERR_ABORTED') {
      throw new Refused('browser_command', `The page couldn't be opened: ${errorText}.`)
    }
    await this.#loaded()
    return this.#title()
  }

  async #title() {
    await this.#check()
    return { text: await this.#ask(function () { return `${this.title}\n${this.location.href}` }) }
  }

  async back() {
    const { currentIndex, entries } = await this.#send('Page.getNavigationHistory')
    const before = entries[currentIndex - 1]
    if (!before || siteOf(before.url) === null) throw new Refused('browser_command', 'There is no page before this one.')
    if (!this.#sites.includes(siteOf(before.url))) throw new Refused('site_not_allowed', this.#notAllowed(siteOf(before.url)))
    await this.#send('Page.navigateToHistoryEntry', { entryId: before.id })
    await this.#loaded()
    return this.#title()
  }

  async reload() {
    await this.#send('Page.reload')
    await this.#loaded()
  }

  async look() {
    const { nodes } = await this.#send('Accessibility.getFullAXTree')
    const { text, elements } = asText(nodes)
    this.#elements = elements
    return { text }
  }

  async click(number) {
    const at = await this.#element(number, function () {
      this.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })
      // Otherwise it would open in a tab that isn't ours.
      const link = this.closest('a, area')
      if (link) link.target = '_self'
      if (this.form) this.form.target = '_self'
      if (this.formTarget) this.formTarget = '_self'
      const [box] = this.getClientRects()
      if (!box) return null
      const at = { x: box.left + box.width / 2, y: box.top + box.height / 2 }
      const hit = this.getRootNode().elementFromPoint(at.x, at.y)
      // A frame of another site could lie over it.
      const isIt = hit && (this.contains(hit) || hit.contains(this) || this.labels?.[0]?.contains(hit))
      return isIt && !['IFRAME', 'FRAME', 'OBJECT', 'EMBED'].includes(hit.tagName) ? at : null
    })
    if (!at) throw new Refused('browser_command', `Something else covers e${number}, or it can't be seen. Look again.`)
    const mouse = { ...at, button: 'left', clickCount: 1 }
    await this.#send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at })
    await this.#send('Input.dispatchMouseEvent', { type: 'mousePressed', ...mouse })
    await this.#send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...mouse })
    await this.#loaded()
  }

  async type(number, text) {
    await this.#element(number, function () {
      this.focus()
      if (this.isContentEditable) this.ownerDocument.getSelection().selectAllChildren(this)
      else this.select()
    })
    await this.#send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Delete', code: 'Delete', windowsVirtualKeyCode: 46 })
    await this.#send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Delete', code: 'Delete', windowsVirtualKeyCode: 46 })
    await this.#send('Input.insertText', { text })
  }

  async press(name) {
    const key = keyOf(name)
    if (!key) throw new Refused('browser_command', `${name} can't be pressed in the user's Chrome.`)
    const { text, ...up } = key
    await this.#send('Input.dispatchKeyEvent', { type: text ? 'keyDown' : 'rawKeyDown', ...key })
    await this.#send('Input.dispatchKeyEvent', { type: 'keyUp', ...up })
    await this.#loaded()
  }

  async choose(number, option) {
    const isThere = await this.#element(number, function (wanted) {
      const found = [...this.options].find((one) => one.value === wanted || one.label.trim() === wanted)
      if (!found) return false
      this.value = found.value
      for (const kind of ['input', 'change']) this.dispatchEvent(new Event(kind, { bubbles: true }))
      return true
    }, option)
    if (!isThere) throw new Refused('browser_command', `There is no such option in e${number}.`)
    await this.#loaded()
  }

  async wait(text) {
    const end = Date.now() + WAITING
    while (Date.now() < end) {
      await this.#check()
      const isThere = await this.#ask(function (text) { return Boolean(this.body?.innerText.includes(text)) }, text).catch(() => false)
      if (isThere) return
      await sleep(200)
    }
    throw new Refused('browser_command', 'The page didn\'t show this within 20 seconds.')
  }

  async answer(accept) {
    if (!this.#dialog) throw new Refused('browser_command', 'The page asks nothing now.')
    await this.#send('Page.handleJavaScriptDialog', { accept })
    this.#dialog = null
    await this.#loaded()
  }

  async size(width, height) {
    await this.#send('Emulation.setDeviceMetricsOverride', { width: Number(width), height: Number(height), deviceScaleFactor: 1, mobile: false })
  }

  async screenshot() {
    return { picture: (await this.#send('Page.captureScreenshot', { format: 'png' })).data }
  }

  async errors() {
    return { text: this.#messages.splice(0).join('\n') }
  }
}

/** All that can be asked for. Anything else doesn't exist, whoever asks. */
const actions = {
  open: (page, address) => page.open(address),
  back: (page) => page.back(),
  reload: (page) => page.reload(),
  look: (page) => page.look(),
  click: (page, number) => page.click(number),
  type: (page, number, text) => page.type(number, text),
  press: (page, key) => page.press(key),
  choose: (page, number, option) => page.choose(number, option),
  wait: (page, text) => page.wait(text),
  accept: (page) => page.answer(true),
  dismiss: (page) => page.answer(false),
  size: (page, width, height) => page.size(width, height),
  screenshot: (page) => page.screenshot(),
  errors: (page) => page.errors(),
}
