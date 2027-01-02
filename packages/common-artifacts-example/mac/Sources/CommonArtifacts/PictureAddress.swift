import Foundation
import ImageIO
import UniformTypeIdentifiers

struct UnreadablePicture: LocalizedError {
    let errorDescription: String? = "This picture can't be read."
}

/// A picture as a `data:` address, small enough to be sent with the page.
enum PictureAddress {
    static func make(from file: URL) throws -> String {
        let isAllowed = file.startAccessingSecurityScopedResource()
        defer { if isAllowed { file.stopAccessingSecurityScopedResource() } }
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil) else { throw UnreadablePicture() }
        if let type = CGImageSourceGetType(source).flatMap({ UTType($0 as String) }), let mime = type.preferredMIMEType,
           sentAsTheyAre.contains(type), let data = try? Data(contentsOf: file), data.count <= largest / 2 {
            return "data:\(mime);base64,\(data.base64EncodedString())"
        }
        var width = widest
        while true {
            let data = try makeJpeg(source, widest: width)
            if data.count * 4 / 3 < largest || width < 200 { return "data:image/jpeg;base64,\(data.base64EncodedString())" }
            width = width * 7 / 10
        }
    }

    private static let sentAsTheyAre: [UTType] = [.png, .jpeg, .gif, .webP]
    private static let widest = 1600
    private static let largest = 400_000

    private static func makeJpeg(_ source: CGImageSource, widest: Int) throws -> Data {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: widest,
        ]
        let data = NSMutableData()
        guard let picture = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary),
              let target = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else { throw UnreadablePicture() }
        CGImageDestinationAddImage(target, picture, [kCGImageDestinationLossyCompressionQuality: 0.8] as CFDictionary)
        guard CGImageDestinationFinalize(target) else { throw UnreadablePicture() }
        return data as Data
    }
}
