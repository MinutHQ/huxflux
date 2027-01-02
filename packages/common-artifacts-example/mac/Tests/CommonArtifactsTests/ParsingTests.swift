import AppKit
import SwiftUI
import Testing

@testable import CommonArtifacts

@Test(arguments: [
    ("44px", 44), ("48.400002px", 48), ("-12px", -12), ("normal", 0), ("nan", 0), ("infinity", 99_999),
    ("340282346638528859811704183484516925440px", 99_999),
])
func pixelsAreParsed(value: String, pixels: Int) {
    #expect(parsePixels(value) == pixels)
}

@Test func missingPixelsAreZero() {
    #expect(parsePixels(nil) == 0)
}

@Test(arguments: [("#2f5d4a", "#2f5d4a"), ("rgb(255, 0, 128)", "#ff0080"), ("rgba(10, 20, 30, 0.5)", "#0a141e")])
func colorsAreParsed(css: String, hex: String) {
    #expect(Color(css: css)?.cssHex == hex)
}

@Test(arguments: ["rgba(0, 0, 0, 0)", "oklch(0.7 0.1 200)", "#fff", ""])
func otherColorsAreNone(css: String) {
    #expect(Color(css: css) == nil)
}

@Test(arguments: ["http://127.0.0.1:4800", "https://example.org"])
func wholeAddressesAreTaken(text: String) {
    #expect(ArtifactServer.parseAddress(text)?.absoluteString == text)
}

@Test(arguments: ["", "127.0.0.1:4900", "localhost:4900", "http://"])
func otherAddressesAreRefused(text: String) {
    #expect(ArtifactServer.parseAddress(text) == nil)
}

private func read(_ json: String) throws -> EditorReport {
    try JSONDecoder().decode(EditorReport.self, from: Data(json.utf8))
}

@Test func stateIsRead() throws {
    let report = try read("""
    {"type":"state","connected":true,"unsent":false,"canUndo":true,"canRedo":false,"version":"a1",
     "people":[{"editor":"7","name":"Helper","device":"for Ada","color":"#2e7d32"}]}
    """)
    guard case .state(let state) = report else { return #expect(Bool(false), "This is a state: \(report)") }
    #expect(state.connected && state.canUndo && state.version == "a1")
    #expect(state.people.map(\.name) == ["Helper"])
}

@Test func selectionInTextIsRead() throws {
    let report = try read("""
    {"type":"selection","selection":{"kind":"text","marks":["bold"],"heading":2,"list":"task","quote":false,"link":null}}
    """)
    guard case .selection(.text(let text)) = report else { return #expect(Bool(false), "This is text: \(report)") }
    #expect(text.marks == [.bold] && text.heading == 2 && text.list == .task && text.link == nil)
}

@Test func selectionInPageIsRead() throws {
    let report = try read("""
    {"type":"selection","selection":{"kind":"page","block":{"id":"6@1","name":"h1"},"around":[],"isFixed":false,
     "marks":[],"heading":1,"link":null,"styles":{"font-size":"44px"}}}
    """)
    guard case .selection(.page(let page)) = report else { return #expect(Bool(false), "This is a page: \(report)") }
    #expect(page.block?.name == "h1" && page.styles["font-size"] == "44px")
}

@Test func laterReportsAreUnknown() throws {
    guard case .unknown = try read(#"{"type":"something new"}"#) else { return #expect(Bool(false), "Nobody knows this report") }
}
