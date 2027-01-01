#!/usr/bin/env bash
# Makes the Kotlin version and tries it with the example hub. Needs `java`, and two paths: `KOTLINC`, the program of
# JetBrains, and `JNA`, the library of that name as a .jar file.
set -euo pipefail
cd "$(dirname "$0")/../../.."

target=${CARGO_TARGET_DIR:-target}
out=$target/bindings/kotlin
library=$target/debug/libhuxflux_bindings
if [ "$(uname)" = Darwin ]; then library=$library.dylib; else library=$library.so; fi
coroutines=$(dirname "$(dirname "$(readlink -f "$KOTLINC")")")/lib/kotlinx-coroutines-core-jvm.jar

cargo build --locked -p huxflux-bindings -p huxflux-example
rm -rf "$out"
cargo run --quiet --locked -p huxflux-bindings --features generate --bin huxflux-bindgen -- \
  generate "$library" --language kotlin --no-format --out-dir "$out"
"$KOTLINC" -nowarn -classpath "$JNA:$coroutines" -include-runtime -d "$out/check.jar" \
  "$out/uniffi/huxflux/huxflux.kt" crates/bindings/kotlin/Check.kt
crates/bindings/with-example-hub.sh java --enable-native-access=ALL-UNNAMED \
  -Djna.library.path="$(dirname "$library")" \
  -classpath "$out/check.jar:$JNA:$coroutines" CheckKt
