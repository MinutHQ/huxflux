#!/usr/bin/env bash
# Tries the package of `package.sh` with the example hub on this Mac, and builds it for iOS.
set -euo pipefail
cd "$(dirname "$0")/../../.."

package=$(cd "${CARGO_TARGET_DIR:-target}/bindings/swift/Huxflux" && pwd)
cargo build --locked -p huxflux-example
swift build --package-path "$package"
crates/bindings/with-example-hub.sh "$(swift build --package-path "$package" --show-bin-path)/HuxfluxCheck"
cd "$package"
xcodebuild build -quiet -scheme Huxflux -destination "generic/platform=iOS Simulator" ARCHS=arm64
