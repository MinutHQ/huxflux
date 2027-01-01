import { MarkdownView } from "./markdown/markdownView"
import { colors } from "./markdown/theme"
import type { Command, Report } from "./messages"
import { colorOf, nameOf } from "./people"
import { Session } from "./session"

/** The editor inside an element. It never connects to anything: whoever owns it carries the messages. */
export class ArtifactEditor {
  private session: Session
  private view: MarkdownView | null = null
  private box: HTMLElement
  private isReadOnly = false
  private isClosed = false
  private lastState = ""
  private willTell = false
  private leaving = new AbortController()

  constructor(
    parent: HTMLElement,
    private report: (report: Report) => void,
  ) {
    const style = document.createElement("style")
    style.textContent = colors
    this.box = document.createElement("div")
    this.box.className = "artifact-editor"
    parent.append(style, this.box)
    this.session = new Session({
      report: (one) => this.pass(one),
      begin: (session) => this.begin(session),
      changed: (event) => this.view?.changed(event),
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
    this.view = new MarkdownView(
      this.box,
      session,
      {
        selected: (selection) => this.report({ type: "selection", selection }),
        follow: (url) => this.report({ type: "follow", url }),
      },
      this.isReadOnly,
    )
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
      version,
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
  }
}
