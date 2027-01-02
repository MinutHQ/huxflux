import SwiftUI

struct StyleInspector: View {
    let session: EditorSession

    var body: some View {
        if let page = session.page, let block = page.block {
            Form {
                Section { BlockPath(session: session, page: page, block: block) }
                if page.isFixed || block.name.isEmpty {
                    Text(page.isFixed
                        ? "This can only be moved or removed here. An agent can change what is in it."
                        : "Choose the block around these words to change how it looks.")
                        .foregroundStyle(.secondary)
                } else {
                    StyleFields(styles: page.styles) { property, value in
                        // A field that loses its cursor may speak up after another block was selected.
                        guard session.page?.block == block else { return }
                        session.perform(.style(property: property, value: value))
                    }
                    .id(block.id)
                }
            }
            .formStyle(.grouped)
        } else {
            ContentUnavailableView("Nothing Selected", systemImage: "cursorarrow.click", description: Text("Click something in the page to change how it looks."))
        }
    }
}

/// The selected block, and the two around it to select instead.
private struct BlockPath: View {
    let session: EditorSession
    let page: PageSelection
    let block: PageSelection.Block

    var body: some View {
        HStack(spacing: 5) {
            ForEach(page.around.suffix(2)) { outer in
                Button(getBlockTitle(outer.name)) { session.perform(.select(block: outer.id)) }.buttonStyle(.link)
                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
            }
            Text(getBlockTitle(block.name)).fontWeight(.semibold)
        }
        .lineLimit(1)
    }
}

private struct StyleFields: View {
    let styles: [String: String]
    let set: (String, String) -> Void

    var body: some View {
        Section("Color") {
            ColorField(title: "Text", value: styles["color"]) { set("color", $0) }
            ColorField(title: "Background", value: styles["background-color"]) { set("background-color", $0) }
        }
        Section("Text") {
            PixelField(title: "Size", value: styles["font-size"], range: 8...200) { set("font-size", $0) }
            Picker("Align", selection: Binding(get: { alignment }, set: { set("text-align", $0) })) {
                Image(systemName: "text.alignleft").accessibilityLabel("Left").tag("left")
                Image(systemName: "text.aligncenter").accessibilityLabel("Center").tag("center")
                Image(systemName: "text.alignright").accessibilityLabel("Right").tag("right")
            }
            .pickerStyle(.segmented)
        }
        Section("Space") {
            PixelField(title: "Inside", value: styles["padding-top"], range: 0...400) { value in
                for side in ["top", "right", "bottom", "left"] { set("padding-\(side)", value) }
            }
            PixelField(title: "Above", value: styles["margin-top"], range: -200...400) { set("margin-top", $0) }
            PixelField(title: "Round corners", value: styles["border-radius"], range: 0...400) { set("border-radius", $0) }
        }
    }

    private var alignment: String {
        switch styles["text-align"] {
        case "start", nil: "left"
        case "end": "right"
        case let side?: side
        }
    }
}

private struct ColorField: View {
    let title: String
    let value: String?
    let change: (String) -> Void

    var body: some View {
        let color = value.flatMap { Color(css: $0) }
        LabeledContent(title) {
            if color == nil { Text("None").foregroundStyle(.secondary) }
            ColorPicker(title, selection: Binding(get: { color ?? .white }, set: { change($0.cssHex) }), supportsOpacity: false)
                .labelsHidden()
        }
    }
}

private struct PixelField: View {
    let title: String
    let value: String?
    let range: ClosedRange<Int>
    let change: (String) -> Void

    var body: some View {
        let pixels = Binding(get: { parsePixels(value) }, set: { set($0) })
        LabeledContent(title) {
            TextField(title, value: pixels, format: .number.grouping(.never))
                .labelsHidden()
                .multilineTextAlignment(.trailing)
                .frame(width: 52)
            Text("px").foregroundStyle(.secondary)
            Stepper(title, value: pixels, in: range).labelsHidden()
        }
    }

    private func set(_ pixels: Int) {
        // Leaving the field sets it again. That must not bring a value from elsewhere into the range.
        guard pixels != parsePixels(value) else { return }
        change("\(min(max(pixels, range.lowerBound), range.upperBound))px")
    }
}

/// A style can be larger than any `Int`, such as `calc(infinity * 1px)` for round corners.
func parsePixels(_ value: String?) -> Int {
    guard let value, let number = Double(value.replacing("px", with: "")), !number.isNaN else { return 0 }
    return Int(min(max(number, -99_999), 99_999).rounded())
}

private func getBlockTitle(_ element: String) -> String {
    let titles = [
        "": "Words", "a": "Link", "body": "Page", "button": "Button", "div": "Box", "figure": "Figure", "footer": "Footer",
        "h1": "Heading 1", "h2": "Heading 2", "h3": "Heading 3", "header": "Header", "img": "Picture", "li": "List item",
        "main": "Main part", "nav": "Navigation", "ol": "List", "p": "Paragraph", "section": "Section", "svg": "Drawing",
        "table": "Table", "td": "Cell", "tr": "Row", "ul": "List",
    ]
    return titles[element] ?? element
}
