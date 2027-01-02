import SwiftUI

extension FocusedValues {
    @Entry var editorSession: EditorSession?
}

struct EditorCommands: Commands {
    @FocusedValue(\.editorSession) private var session

    var body: some Commands {
        CommandGroup(replacing: .undoRedo) {
            Button("Undo") { undo(Selector(("undo:")), .undo) }.keyboardShortcut("z")
            Button("Redo") { undo(Selector(("redo:")), .redo) }.keyboardShortcut("z", modifiers: [.command, .shift])
        }
        CommandMenu("Format") {
            Group {
                Button("Bold") { session?.perform(.mark(.bold)) }.keyboardShortcut("b")
                Button("Italic") { session?.perform(.mark(.italic)) }.keyboardShortcut("i")
                Button("Strikethrough") { session?.perform(.mark(.strike)) }.keyboardShortcut("x", modifiers: [.command, .shift])
                Button("Code") { session?.perform(.mark(.code)) }.keyboardShortcut("e")
                Divider()
                Button("Body") { session?.perform(.heading(0)) }.keyboardShortcut("0", modifiers: [.command, .option])
                ForEach(1..<4) { level in
                    Button("Heading \(level)") { session?.perform(.heading(level)) }
                        .keyboardShortcut(KeyEquivalent(Character("\(level)")), modifiers: [.command, .option])
                }
            }
            .disabled(session?.hasPlace != true)
        }
    }

    /// A text field of the app has its own undo. Everything else belongs to the editor.
    private func undo(_ ofTextField: Selector, _ ofEditor: EditorAction) {
        if NSApp.keyWindow?.firstResponder is NSTextView {
            NSApp.sendAction(ofTextField, to: nil, from: nil)
        } else {
            session?.perform(ofEditor)
        }
    }
}
