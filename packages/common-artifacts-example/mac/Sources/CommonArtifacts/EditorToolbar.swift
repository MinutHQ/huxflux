import SwiftUI
import UniformTypeIdentifiers

struct EditorToolbar: ToolbarContent {
    let session: EditorSession
    let isPage: Bool

    var body: some ToolbarContent {
        // Each is its own item, and says itself when it is off: in a shared one, SwiftUI turns the neighbours off too.
        ToolbarItem(placement: .secondaryAction) {
            ControlGroup {
                ActionButton(session: session, title: "Undo", symbol: "arrow.uturn.backward", action: .undo).disabled(!session.state.canUndo)
                ActionButton(session: session, title: "Redo", symbol: "arrow.uturn.forward", action: .redo).disabled(!session.state.canRedo)
            }
        }
        ToolbarItem(placement: .secondaryAction) {
            HeadingMenu(session: session).disabled(!session.hasPlace)
        }
        ToolbarItem(placement: .secondaryAction) {
            ControlGroup {
                ActionToggle(session: session, title: "Bold", symbol: "bold", action: .mark(.bold), isOn: session.marks.contains(.bold))
                ActionToggle(session: session, title: "Italic", symbol: "italic", action: .mark(.italic), isOn: session.marks.contains(.italic))
                ActionToggle(session: session, title: "Strikethrough", symbol: "strikethrough", action: .mark(.strike), isOn: session.marks.contains(.strike))
                ActionToggle(session: session, title: "Code", symbol: "chevron.left.forwardslash.chevron.right", action: .mark(.code), isOn: session.marks.contains(.code))
            }
            .disabled(!session.hasPlace)
        }
        ToolbarItem(placement: .secondaryAction) {
            Group {
                if isPage { blockButtons } else { paragraphButtons }
            }
            .disabled(!session.hasPlace)
        }
        ToolbarItem(placement: .secondaryAction) {
            LinkButton(session: session).disabled(!session.hasPlace)
        }
        if isPage {
            ToolbarItem(placement: .secondaryAction) {
                PictureButton(session: session).disabled(!session.hasPlace)
            }
        }
    }

    private var paragraphButtons: some View {
        ControlGroup {
            ActionToggle(session: session, title: "List", symbol: "list.bullet", action: .list(.bullet), isOn: session.text?.list == .bullet)
            ActionToggle(session: session, title: "Numbered list", symbol: "list.number", action: .list(.ordered), isOn: session.text?.list == .ordered)
            ActionToggle(session: session, title: "Tasks", symbol: "checklist", action: .list(.task), isOn: session.text?.list == .task)
            ActionToggle(session: session, title: "Quote", symbol: "text.quote", action: .quote, isOn: session.text?.quote == true)
        }
    }

    private var blockButtons: some View {
        ControlGroup {
            ActionButton(session: session, title: "Move up", symbol: "arrow.up", action: .move(to: "before"))
            ActionButton(session: session, title: "Move down", symbol: "arrow.down", action: .move(to: "after"))
            ActionButton(session: session, title: "Duplicate", symbol: "plus.square.on.square", action: .duplicate)
            ActionButton(session: session, title: "Remove", symbol: "trash", action: .remove)
        }
    }
}

private struct ActionButton: View {
    let session: EditorSession
    let title: String
    let symbol: String
    let action: EditorAction

    var body: some View {
        Button(title, systemImage: symbol) { session.perform(action) }.help(title)
    }
}

private struct ActionToggle: View {
    let session: EditorSession
    let title: String
    let symbol: String
    let action: EditorAction
    let isOn: Bool

    var body: some View {
        Toggle(title, systemImage: symbol, isOn: Binding(get: { isOn }, set: { _ in session.perform(action) })).help(title)
    }
}

private struct HeadingMenu: View {
    let session: EditorSession

    var body: some View {
        Picker("Paragraph style", selection: Binding(get: { session.heading }, set: { session.perform(.heading($0)) })) {
            Text("Body").tag(0)
            ForEach(1..<7) { Text("Heading \($0)").tag($0) }
        }
        .pickerStyle(.menu)
        .help("Paragraph style")
    }
}

private struct LinkButton: View {
    let session: EditorSession
    @State private var isOpen = false
    @State private var address = ""

    var body: some View {
        Toggle("Link", systemImage: "link", isOn: Binding(get: { session.link != nil }, set: { _ in open() }))
            .help("Link")
            .popover(isPresented: $isOpen, arrowEdge: .bottom) {
                HStack {
                    TextField("Address", text: $address, prompt: Text("https://"))
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 260)
                        .onSubmit(finish)
                    Button(isRemoving ? "Remove" : "Set", action: finish).keyboardShortcut(.defaultAction)
                }
                .padding(12)
            }
    }

    private var typed: String { address.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var isRemoving: Bool { typed.isEmpty && session.link != nil }

    private func open() {
        address = session.link ?? ""
        isOpen = true
    }

    private func finish() {
        guard isOpen else { return }
        isOpen = false
        session.perform(.link(typed))
        session.perform(.focus)
    }
}

private struct PictureButton: View {
    let session: EditorSession
    @State private var isChoosing = false

    var body: some View {
        Button("Picture", systemImage: "photo") { isChoosing = true }
            .help("Another picture for the selected one, or a new one after this block")
            .fileImporter(isPresented: $isChoosing, allowedContentTypes: [.image]) { result in
                do {
                    session.perform(.picture(url: try PictureAddress.make(from: result.get())))
                } catch {
                    session.notice = error.localizedDescription
                }
            }
    }
}
