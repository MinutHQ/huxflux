import Foundation

// What the editor and the app say to each other: `packages/artifact-editor/src/messages.ts`, as far as this app needs it.

enum TextMark: String, Decodable {
    case bold, italic, strike, code
}

enum ListKind: String, Decodable {
    case bullet, ordered, task
}

/// What a button does. `json` is the `Action` of the editor.
enum EditorAction {
    case undo, redo, focus, quote, duplicate, remove
    case mark(TextMark)
    case heading(Int)
    case list(ListKind)
    case link(String)
    case style(property: String, value: String)
    case picture(url: String)
    case move(to: String)
    case select(block: String)

    var json: [String: Any] {
        switch self {
        case .undo: ["name": "undo"]
        case .redo: ["name": "redo"]
        case .focus: ["name": "focus"]
        case .quote: ["name": "quote"]
        case .duplicate: ["name": "duplicate"]
        case .remove: ["name": "remove"]
        case .mark(let mark): ["name": mark.rawValue]
        case .heading(let level): ["name": "heading", "level": level]
        case .list(let kind): ["name": "list", "kind": kind.rawValue]
        case .link(let url): ["name": "link", "url": url]
        case .style(let property, let value): ["name": "style", "property": property, "value": value]
        case .picture(let url): ["name": "picture", "url": url, "alt": ""]
        case .move(let to): ["name": "move", "to": to]
        case .select(let block): ["name": "select", "block": block]
        }
    }
}

struct EditorState: Decodable {
    struct Visitor: Decodable, Identifiable {
        let editor: String
        let name: String
        let device: String
        let color: String
        var id: String { editor }
    }

    var connected = false
    var unsent = false
    var canUndo = false
    var canRedo = false
    var version = ""
    var people: [Visitor] = []
}

extension EditorState {
    private enum Key: CodingKey { case connected, unsent, canUndo, canRedo, version, people }

    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: Key.self)
        connected = try values.decode(Bool.self, forKey: .connected)
        unsent = try values.decode(Bool.self, forKey: .unsent)
        canUndo = try values.decode(Bool.self, forKey: .canUndo)
        canRedo = try values.decode(Bool.self, forKey: .canRedo)
        people = try values.decode([Visitor].self, forKey: .people)
        // A server may count its versions or name them.
        version = try (try? values.decode(Int.self, forKey: .version)).map(String.init) ?? values.decode(String.self, forKey: .version)
    }
}

struct TextSelection: Decodable {
    let marks: [TextMark]
    let heading: Int
    let list: ListKind?
    let quote: Bool
    let link: String?
}

struct PageSelection: Decodable {
    struct Block: Decodable, Identifiable, Equatable {
        let id: String
        let name: String
    }

    let block: Block?
    let around: [Block]
    let isFixed: Bool
    let marks: [TextMark]
    let heading: Int
    let link: String?
    let styles: [String: String]
}

enum EditorSelection: Decodable {
    case text(TextSelection)
    case page(PageSelection)

    private enum Key: CodingKey { case kind }

    init(from decoder: Decoder) throws {
        let kind = try decoder.container(keyedBy: Key.self).decode(String.self, forKey: .kind)
        switch kind {
        case "text": self = .text(try TextSelection(from: decoder))
        case "page": self = .page(try PageSelection(from: decoder))
        default: throw DecodingError.dataCorrupted(.init(codingPath: decoder.codingPath, debugDescription: "Unknown selection \(kind)"))
        }
    }
}

enum EditorReport: Decodable {
    case ready
    case state(EditorState)
    case selection(EditorSelection)
    case page(isEmpty: Bool)
    case follow(url: String)
    case closed(message: String)
    case kept(text: String)
    /// A later editor may say more than this app knows.
    case unknown

    private enum Key: CodingKey { case type, selection, isEmpty, url, message, text }

    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: Key.self)
        switch try values.decode(String.self, forKey: .type) {
        case "ready": self = .ready
        case "state": self = .state(try EditorState(from: decoder))
        case "selection": self = .selection(try values.decode(EditorSelection.self, forKey: .selection))
        case "page": self = .page(isEmpty: try values.decode(Bool.self, forKey: .isEmpty))
        case "follow": self = .follow(url: try values.decode(String.self, forKey: .url))
        case "closed": self = .closed(message: try values.decode(String.self, forKey: .message))
        case "kept": self = .kept(text: try values.decode(String.self, forKey: .text))
        default: self = .unknown
        }
    }
}
