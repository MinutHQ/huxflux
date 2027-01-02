import SwiftUI

@main
struct CommonArtifactsApp: App {
    @AppStorage("appearance") private var appearance = Appearance.system

    var body: some Scene {
        WindowGroup {
            LibraryWindow()
                .onChange(of: appearance, initial: true) { NSApp.appearance = appearance.look }
        }
        .defaultSize(width: 1320, height: 820)
        .commands {
            SidebarCommands()
            InspectorCommands()
            EditorCommands()
            CommandGroup(before: .toolbar) {
                Picker("Appearance", selection: $appearance) {
                    ForEach(Appearance.allCases, id: \.self) { Text($0.rawValue.capitalized) }
                }
            }
        }
    }
}

enum Appearance: String, CaseIterable {
    case system, light, dark

    var look: NSAppearance? {
        switch self {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }
}
