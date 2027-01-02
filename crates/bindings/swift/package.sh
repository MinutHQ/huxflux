#!/usr/bin/env bash
# Makes the Swift package in target/bindings/swift/Huxflux. Needs a Mac with Xcode. `package.sh debug` is quicker, and
# only for this Mac and the simulator. Without `debug`, it is for apps: also for devices, and optimized.
set -euo pipefail
cd "$(dirname "$0")/../../.."

target=${CARGO_TARGET_DIR:-target}
out=$target/bindings/swift
made=$out/Huxflux
if [ "${1:-release}" = debug ]; then
  profile=dev folder=debug platforms=(aarch64-apple-darwin aarch64-apple-ios-sim)
else
  profile=release folder=release platforms=(aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim)
fi
# As in Package.swift.
export MACOSX_DEPLOYMENT_TARGET=13.0 IPHONEOS_DEPLOYMENT_TARGET=16.0

rm -rf "$out"
mkdir -p "$out/headers" "$made/Sources/Huxflux"
cargo build --locked -p huxflux-bindings
cargo run --quiet --locked -p huxflux-bindings --features generate --bin huxflux-bindgen -- \
  generate "$target/debug/libhuxflux_bindings.dylib" --language swift --no-format --out-dir "$out"
mv "$out/huxfluxFFI.h" "$out/headers/"
mv "$out/huxfluxFFI.modulemap" "$out/headers/module.modulemap"
mv "$out/huxflux.swift" "$made/Sources/Huxflux/"
cp -R crates/bindings/swift/Package.swift crates/bindings/swift/Sources "$made/"

libraries=()
for platform in "${platforms[@]}"; do
  cargo rustc --locked -p huxflux-bindings --lib --crate-type staticlib --profile "$profile" --target "$platform"
  libraries+=(-library "$target/$platform/$folder/libhuxflux_bindings.a" -headers "$out/headers")
done
xcodebuild -create-xcframework "${libraries[@]}" -output "$made/huxfluxFFI.xcframework"
