/**
 * Everything that an app and the editor say to each other. Both directions are JSON, so it works the same in a web
 * page and in the web view of an app. Ignore a `type` that you don't know.
 */

/** Somebody else who has the document open. `by` comes from the hub, so a name in it can be trusted. */
export interface Person {
  editor: string
  by: { person?: { name: string } | null; agent?: { name: string } | null }
  device: string
  cursor?: string | null | undefined
}

/** What a server may send: a number, or a text. The editor itself always says it as text. */
export type Version = number | string

/** The first event of `GET /v1/artifacts/{id}/editing`. */
export interface Opened {
  document: string
  editor: string
  kind: string
  version: Version
  changes: string
  known: string
  people: Person[]
}

/** All later events of it. */
export type News =
  /** `agent` is the name of the agent that did it, and `editor` its place among the people if it has one. */
  | { type: "changed"; changes: string; agent?: string; editor?: string }
  | { type: "people"; people: Person[] }
  | { type: "cursor"; editor: string; cursor?: string | null }
  | { type: "saved"; version: Version }
  | { type: "closed"; code: string; message: string; again: boolean }

/** What a button of the app does. `on` is missing to switch between both. */
export type Action =
  | { name: "bold" | "italic" | "strike" | "code" }
  | { name: "heading"; level: 0 | 1 | 2 | 3 | 4 | 5 | 6 }
  | { name: "list"; kind: "bullet" | "ordered" | "task" }
  | { name: "quote" }
  | { name: "link"; url: string }
  | { name: "insert"; text: string }
  | { name: "undo" | "redo" | "focus" | "blur" }
  /** The rest is for pages, and about the block that is selected. `null` gives it back what the file says. */
  | { name: "style"; property: StyleName; value: string | null }
  /** Another picture for the one that is selected, or a new one after this block. `url` begins with `data:`, or is a
   * file of the artifact. */
  | { name: "picture"; url: string; alt?: string }
  | { name: "alt"; text: string }
  | { name: "move"; to: "before" | "after" }
  | { name: "duplicate" | "remove" }
  /** A block by its `id`, the one around this one, or none. */
  | { name: "select"; block: string | "around" | null }

export type StyleName =
  | "color"
  | "background-color"
  | "border-radius"
  | "font-size"
  | "font-weight"
  | "gap"
  | "line-height"
  | "text-align"
  | "width"
  | "max-width"
  | `${"margin" | "padding"}-${"top" | "right" | "bottom" | "left"}`

/** From the app to the editor. */
export type Command =
  /** The stream is open, and this is the data of its event `open`. */
  | { type: "open"; data: Opened }
  /** The data of an event `news`. */
  | { type: "news"; data: News }
  /** The stream has ended or couldn't be opened. `code` is that of the hub's error, if there was one. */
  | { type: "offline"; code?: string | undefined }
  /** What became of a `send`. Without `code`, it arrived. Use `no_connection` if the hub didn't answer. */
  | { type: "answer"; id: number; code?: string | undefined }
  | { type: "do"; action: Action }
  | { type: "look"; dark?: boolean; readOnly?: boolean; textSize?: number }
  /** What became of a `load`: the file as a `data:` address, or `null` if there is none. */
  | { type: "loaded"; path: string; url: string | null }

/** Where the user is. Other kinds of documents will have other kinds of selections. */
export interface TextSelection {
  kind: "text"
  /** In UTF-16 units, and each line break is one. Both are the same without selected text. */
  from: number
  to: number
  marks: Array<"bold" | "italic" | "strike" | "code">
  /** From 1 to 6, or 0. */
  heading: number
  list: "bullet" | "ordered" | "task" | null
  quote: boolean
  link: string | null
}

/** Where the user is in a page. */
export interface PageSelection {
  kind: "page"
  /** `null` if nothing is selected. `name` is the element, such as `p`, and empty for words without one. */
  block: { id: string; name: string } | null
  /** What the block is in, from the outside. */
  around: Array<{ id: string; name: string }>
  /** The cursor is in the words of the block. Otherwise it is selected as a whole. */
  isText: boolean
  /** Only as a whole, such as a drawing or a video. An agent can change what is in it. */
  isFixed: boolean
  marks: Array<"bold" | "italic" | "strike" | "code">
  heading: number
  link: string | null
  /** If it is one. */
  picture: { alt: string } | null
  /** As it looks now. */
  styles: Partial<Record<StyleName, string>>
}

/** What the user wrote and the hub doesn't have. Keep it on the device, so that it isn't lost with the editor. */
export interface Unsent {
  /** With these three, it can be sent without an editor: open the stream as this editor, and post it to `changes`. */
  document: string
  editor: string
  changes: string
  /** The new words, to show to the user if it can't be sent any more. */
  words: string
}

/** From the editor to the app. */
export type Report =
  /** Once, at the start. */
  | { type: "ready" }
  /** Open the stream, with these parameters, and end the one before. Comes again when it is time for the next try. */
  | { type: "connect"; query: { document?: string; editor?: string; has?: string } }
  /** Post `body` to `/v1/artifacts/{id}/editing/{to}`, and answer with its `id`. */
  | { type: "send"; id: number; to: "changes" | "cursor"; body: unknown }
  | {
      type: "state"
      connected: boolean
      /** Something that the user wrote isn't in the hub yet. */
      unsent: boolean
      canUndo: boolean
      canRedo: boolean
      /** The version of the artifact that was saved last, always as text. Empty until the document is open. */
      version: string
      people: Array<{ editor: string; name: string; device: string; color: string }>
    }
  /** Replace what you kept before for this editor, or forget it with `null`. */
  | { type: "keep"; unsent: Unsent | null }
  | { type: "selection"; selection: TextSelection | PageSelection }
  /** Once for a page. Its scripts are off while it is edited, so what they make isn't there. `isEmpty` says that there
   * is nothing to edit by hand. */
  | { type: "page"; hasScripts: boolean; isEmpty: boolean }
  /** The page needs one of its own files. Answer with `loaded`. */
  | { type: "load"; path: string }
  /** The user wants to open this. The editor never does by itself. */
  | { type: "follow"; url: string }
  /** Editing is over, until the app connects again. Say why. */
  | { type: "closed"; code: string; message: string }
  /** The document began again while this editor was away, and these words of the user didn't fit in. Offer them,
   * and forget what you kept. */
  | { type: "kept"; text: string }
