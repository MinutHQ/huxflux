import SwiftUI

extension Color {
    /// From `#rrggbb` or `rgb(…)`. `nil` if it is fully transparent or something else.
    init?(css: String) {
        if css.hasPrefix("#"), css.count == 7, let number = Int(css.dropFirst(), radix: 16) {
            self.init(.sRGB, red: Double(number >> 16 & 255) / 255, green: Double(number >> 8 & 255) / 255, blue: Double(number & 255) / 255)
            return
        }
        guard css.hasPrefix("rgb") else { return nil }
        let numbers = css.split { !"0123456789.".contains($0) }.compactMap { Double($0) }
        guard numbers.count >= 3, numbers.count == 3 || numbers[3] > 0 else { return nil }
        self.init(.sRGB, red: numbers[0] / 255, green: numbers[1] / 255, blue: numbers[2] / 255)
    }

    var cssHex: String {
        let color = NSColor(self).usingColorSpace(.sRGB) ?? .black
        let parts = [color.redComponent, color.greenComponent, color.blueComponent].map { Int((min(max($0, 0), 1) * 255).rounded()) }
        return String(format: "#%02x%02x%02x", parts[0], parts[1], parts[2])
    }
}
