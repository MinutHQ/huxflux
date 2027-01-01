# bindings

The [SDK](../sdk/README.md) for Swift and Kotlin. [UniFFI](https://github.com/mozilla/uniffi-rs) writes their code from the Rust code here, which only changes types. What everything does and the rules for apps are in the SDK's README. The Linux app uses the SDK directly.

| In the SDK | Here |
|---|---|
| `Sdk::open` | `openSdk` |
| `next_state` | `hub.states()`, and then `next()` again and again. The first one is the state now |
| `Problem` | The error `HubProblem.Failed` with `code` and `text` |
| `Keys` | `KeyStore`, which the app writes. What it throws becomes `keys_unavailable` |
| `localhost` with `Chosen` | `localhost(workspace, ports)`. Without `ports`, all of them. `next()` again and again, as for `states` |
| `Hub::edit` | `hub.edit(artifact)`. Call `next()` again and again, and `hear` for each message of the editor |
| Dropping a value | Swift does it by itself. In Kotlin, call `close()` on everything that you got. The folder is free again once nothing is left, or after `await sdk.end()` |

Waiting is `async` in Swift and `suspend` in Kotlin. **When its task is cancelled, it stops at once,** with `CancellationError` or `CancellationException`. Nothing is lost: what comes later is for the next call, and a command that was begun goes on. Only `sdk.end()` and `page.answer(…)` go on in Swift until they are done, because they can't fail.

UniFFI can't cancel from Swift yet, so our [generator](src/bin/huxflux-bindgen.rs) adds that to the one function through which every call goes. It stops with an error if a new version of UniFFI writes something else there.

## Swift

Needs a Mac with Xcode. The package is then in `target/bindings/swift/Huxflux`, for Macs with Apple's processors, iOS devices and the simulator:

```sh
crates/bindings/swift/package.sh
crates/bindings/swift/check.sh
```

`check.sh` runs [Check.swift](swift/Sources/HuxfluxCheck/Check.swift) with the example hub.

## Kotlin

```sh
KOTLINC=…/kotlinc/bin/kotlinc JNA=…/jna.jar crates/bindings/kotlin/check.sh
```

This makes the code in `target/bindings/kotlin` and runs [Check.kt](kotlin/Check.kt) with the example hub. An Android app needs JNA 5.17 as `.aar`, `kotlinx-coroutines`, and the library for each processor, built with Android's NDK.

## What has been tried

| | |
|---|---|
| Kotlin on Linux with Java | Everything in `Check.kt`, in CI |
| Swift on a Mac with an Apple processor | Everything in `Check.swift`, in CI |
| iOS | It is built for the simulator in CI, and has never run there or on a device. The optimized package for devices was never built |
| Android | Nothing. It has not been built for it either |
