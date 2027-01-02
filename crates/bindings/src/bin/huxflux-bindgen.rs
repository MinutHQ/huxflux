//! Writes the Swift and Kotlin code for the library. Its arguments are those of `uniffi-bindgen`.

use std::{error::Error, fs, path::Path};

/// In the function through which every `async` call goes. `UniFFI` has no way to cancel one from Swift yet, although
/// its Rust side can. Calls that can't fail go on, because Swift ends the program if they throw.
const CANCELLABLE: [(&str, &str); 4] = [
    (
        "    freeFunc: (UInt64) -> (),\n",
        "    freeFunc: (UInt64) -> (),\n    cancelFunc: @escaping @Sendable (UInt64) -> (),\n",
    ),
    (
        "        pollResult = await withUnsafeContinuation {\n",
        "        pollResult = await withTaskCancellationHandler { await withUnsafeContinuation {\n",
    ),
    (
        "                uniffiContinuationHandleMap.insert(obj: $0)\n            )\n        }\n",
        "                uniffiContinuationHandleMap.insert(obj: $0)\n            )\n        } } onCancel: {\n            \
         if canFail { cancelFunc(rustFuture) }\n        }\n",
    ),
    ("fatalError(\"Cancellation not supported yet\")", "throw CancellationError()"),
];

#[expect(clippy::disallowed_methods, reason = "nothing else runs in this program")]
fn main() -> Result<(), Box<dyn Error>> {
    uniffi::uniffi_bindgen_main();
    let arguments: Vec<_> = std::env::args().collect();
    let value = |name: &str| arguments.iter().skip_while(|one| *one != name).nth(1).map(String::as_str);
    if value("--language") == Some("swift") {
        let file = Path::new(value("--out-dir").ok_or("--out-dir is missing")?).join("huxflux.swift");
        fs::write(&file, cancellable(fs::read_to_string(&file)?)?)?;
    }
    Ok(())
}

/// Refuses code that it doesn't know, such as of a newer `UniFFI`.
fn cancellable(mut code: String) -> Result<String, String> {
    for (from, to) in CANCELLABLE {
        if code.matches(from).count() != 1 {
            return Err(format!("UniFFI writes other code for Swift now. Look at how it waits:\n{from}"));
        }
        code = code.replace(from, to);
    }
    let begin = "    let rustFuture = rustFutureFunc()\n";
    code = code.replace(begin, &format!("{begin}    let canFail = errorHandler != nil\n"));
    let mut lines = Vec::new();
    for line in code.lines() {
        lines.push(line.to_owned());
        if line.contains("freeFunc: ffi_") {
            lines.push(line.replace("freeFunc:", "cancelFunc:").replace("_future_free_", "_future_cancel_"));
        }
    }
    Ok(lines.join("\n") + "\n")
}
