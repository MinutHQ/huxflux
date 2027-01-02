const TYPES: &[(&str, &str)] = &[
    ("avif", "image/avif"),
    ("bmp", "image/bmp"),
    ("css", "text/css"),
    ("csv", "text/csv"),
    ("gif", "image/gif"),
    ("glb", "model/gltf-binary"),
    ("gltf", "model/gltf+json"),
    ("htm", "text/html"),
    ("html", "text/html"),
    ("ico", "image/x-icon"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("js", "text/javascript"),
    ("json", "application/json"),
    ("markdown", "text/markdown"),
    ("md", "text/markdown"),
    ("mjs", "text/javascript"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("ogg", "audio/ogg"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("svg", "image/svg+xml"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain"),
    ("wasm", "application/wasm"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
    ("webp", "image/webp"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("xml", "application/xml"),
];

/// What a file is by its name, without looking inside.
pub fn media_type(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase());
    let known = TYPES.iter().find(|(known, _)| ending.as_deref() == Some(known));
    known.map_or("application/octet-stream", |(_, media_type)| media_type)
}

/// The kind of an artifact that opens a file of this type.
pub fn kind_of(media_type: &str) -> &'static str {
    match media_type {
        // An SVG can have scripts, so it needs the same protection as a page.
        "text/html" | "image/svg+xml" => "html",
        "text/markdown" => "markdown",
        "application/pdf" => "pdf",
        "text/csv" => "table",
        other => match other.split_once('/') {
            Some(("image", _)) => "image",
            Some(("video", _)) => "video",
            Some(("model", _)) => "model",
            _ => "file",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ending_of_the_name_decides() {
        for (path, expected) in [
            ("a/index.HTML", "text/html"),
            ("a.html/b", "application/octet-stream"),
            ("a.html.png", "image/png"),
            ("html", "application/octet-stream"),
            ("app.js", "text/javascript"),
        ] {
            assert_eq!(media_type(path), expected, "{path}");
        }
    }
}
