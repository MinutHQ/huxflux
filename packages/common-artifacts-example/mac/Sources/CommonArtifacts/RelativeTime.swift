import Foundation

/// "just now", "5 min. ago"
func formatRelativeTime(_ timestamp: String) -> String {
    guard let date = try? Date(timestamp, strategy: Date.ISO8601FormatStyle(includingFractionalSeconds: true)) else { return "" }
    if Date.now.timeIntervalSince(date) < 45 { return "just now" }
    return date.formatted(.relative(presentation: .numeric, unitsStyle: .abbreviated))
}
