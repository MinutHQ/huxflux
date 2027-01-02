import type { LoroEventBatch } from "loro-crdt/base64"

import { PageView } from "./page/pageView.ts"
import { MarkdownView } from "./markdown/markdownView.ts"
import { colors } from "./markdown/theme.ts"
import type { Action, Command, PageSelection, Person, Report, TextSelection } from "./messages.ts"
import { colorOf, nameOf } from "./people.ts"
import { Session } from "./session.ts"

interface View {
  act(action: Action): void
  /** `agent` is its colour, if an agent did it. */
  changed(event: LoroEventBatch, agent: string | null): void
  showPeople(people: Person[]): void
  lock(isLocked: boolean): void
  measure(): void
  end(): void
}

/** The editor inside an element. It never connects to anything: whoever owns it carries the messages. */
export class ArtifactEditor {
  private session: Session
  private view: View | null = null
  private box: HTMLElement
  private style = document.createElement("style")
  private isReadOnly = false
  private isClosed = false
  private lastState = ""
  private willTell = false
  private leaving = new AbortController()

  constructor(
    parent: HTMLElement,
    private report: (report: Report) => void,
  ) {
    this.style.textContent = colors
    this.box = document.createElement("div")
    this.box.className = "artifact-editor"
    parent.append(this.style, this.box)
    this.session = new Session({
      report: (one) => this.pass(one),
      begin: (session) => this.begin(session),
      changed: (event, agent) => this.view?.changed(event, agent),
      peopleChanged: (people) => {
        this.view?.showPeople(people)
        this.tell()
      },
    })
    this.session.tell = () => this.tell()
    // A phone may end the page right after it is hidden, without a word.
    const keep = () => this.session.keep()
    document.addEventListener("visibilitychange", keep, { signal: this.leaving.signal })
    window.addEventListener("pagehide", keep, { signal: this.leaving.signal })
  }

  start(): void {
    this.report({ type: "ready" })
    this.connect()
  }

  /** Tries at once, such as when the app comes back to the front. */
  connect(): void {
    this.session.connect()
  }

  do(command: Command): void {
    if (command.type === "open") {
      this.isClosed = false
      this.session.open(command.data)
      this.lock()
    } else if (command.type === "news") this.session.hear(command.data)
    else if (command.type === "offline") this.session.offline(command.code)
    else if (command.type === "answer") this.session.answer(command.id, command.code)
    else if (command.type === "do") this.view?.act(command.action)
    else if (command.type === "look") this.look(command)
    else if (command.type === "loaded" && this.view instanceof PageView) this.view.loaded(command.path, command.url)
    this.tell()
  }

  private pass(report: Report): void {
    if (report.type === "closed") {
      this.isClosed = true
      this.lock()
    }
    this.report(report)
  }

  private begin(session: Session): void {
    this.view?.end()
    this.box.replaceChildren()
    const selected = (selection: TextSelection | PageSelection) => this.report({ type: "selection", selection })
    const follow = (url: string) => this.report({ type: "follow", url })
    if (session.kind === "html") {
      const load = (path: string) => this.report({ type: "load", path })
      const opened = (page: { hasScripts: boolean; isEmpty: boolean }) => this.report({ type: "page", ...page })
      this.view = new PageView(this.box, session, { selected, follow, load, opened }, this.isReadOnly)
    } else this.view = new MarkdownView(this.box, session, { selected, follow }, this.isReadOnly)
  }

  private look({ dark, readOnly, textSize }: { dark?: boolean; readOnly?: boolean; textSize?: number }): void {
    if (dark !== undefined) this.box.classList.toggle("dark", dark)
    if (readOnly !== undefined) this.isReadOnly = readOnly
    if (textSize !== undefined) this.box.style.setProperty("--editor-size", `${textSize}px`)
    this.lock()
    this.view?.measure()
  }

  private lock(): void {
    this.view?.lock(this.isReadOnly || this.isClosed)
  }

  /** One for many changes at once, and only if something is different. */
  private tell(): void {
    if (this.willTell) return
    this.willTell = true
    queueMicrotask(() => {
      this.willTell = false
      const state = this.state()
      const text = JSON.stringify(state)
      if (text === this.lastState) return
      this.lastState = text
      this.report(state)
    })
  }

  private state(): Report {
    const { connected, unsent, undoManager, version, people } = this.session
    return {
      type: "state",
      connected,
      unsent,
      canUndo: undoManager?.canUndo() ?? false,
      canRedo: undoManager?.canRedo() ?? false,
      version: String(version),
      people: people.map((one) => {
        return { editor: one.editor, name: nameOf(one), device: one.device, color: colorOf(one.editor) }
      }),
    }
  }

  end(): void {
    this.session.keep()
    this.leaving.abort()
    this.session.end()
    this.view?.end()
    this.box.remove()
    this.style.remove()
  }
}
