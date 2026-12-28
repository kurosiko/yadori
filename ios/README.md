# Yadori for iPhone (iOS)

Native SwiftUI (iOS 17+, Swift 5.9, zero third-party Swift dependencies) host for Yadori using the shared Rust core (`yadori-core`), Wasmtime Pulley interpreter (`pulley64`, no JIT), Secure Enclave / Keychain, and direct APNs HTTP/2 wake from the Cloudflare Workers relay.

Design decisions and constraints are recorded in [ADR-0012](../docs/adr/0012-ios-port.md).

## Prerequisites (macOS)

- macOS with Xcode 16+ (iOS 17+ SDK / Simulator)
- Rust toolchain matching `rust-toolchain.toml`
- Rust iOS targets:
  ```bash
  rustup target add aarch64-apple-ios aarch64-apple-ios-sim
  # Optional, for Intel iOS Simulator:
  rustup target add x86_64-apple-ios
  ```
- [XcodeGen](https://github.com/yonaskolb/XcodeGen) and CMake (required by `aws-lc-rs`):
  ```bash
  brew install xcodegen cmake
  ```

## Build & Run

1. Build the Rust static XCFramework and UniFFI Swift bindings:
   ```bash
   ./scripts/build-ios-libs.sh --debug
   # Fast Simulator-only build:
   # ./scripts/build-ios-libs.sh --debug --sim-only
   # On Linux (Swift bindings generation only, no XCFramework):
   # ./scripts/build-ios-libs.sh --bindgen-only
   ```
2. Generate and open the Xcode project:
   ```bash
   cd ios
   xcodegen generate
   open Yadori.xcodeproj
   ```
3. Run tests from the command line:
   ```bash
   xcodebuild test \
     -project ios/Yadori.xcodeproj \
     -scheme YadoriApp \
     -destination "platform=iOS Simulator,name=iPhone 16" \
     CODE_SIGNING_ALLOWED=NO
   ```

## Signing & Push Notifications (Free Apple ID vs Paid Developer Program)

- **Free Apple ID (Personal Team)**: Works immediately with **foreground mode** (and optional *Keep screen awake while connected*). Push Notifications entitlement is **disabled by default** in `ios/project.yml` so unsigned CI and Personal Team builds succeed without errors.
- **Paid Apple Developer Program (APNs wake enabled)**:
  1. Uncomment `CODE_SIGN_ENTITLEMENTS: YadoriApp/YadoriApp.entitlements` in `ios/project.yml` (change `aps-environment` to `production` for TestFlight / App Store builds).
  2. Set `DEVELOPMENT_TEAM` to your Apple Developer Team ID and regenerate `ios/Yadori.xcodeproj` with `xcodegen generate`.
  3. Enable the **Push Notifications** capability for `io.github.kurosiko.yadori` in Apple Developer portal.
  4. Configure an APNs Auth Key (`.p8`) on your Cloudflare Workers relay:
     ```bash
     npx wrangler secret put APNS_TEAM_ID --env production
     npx wrangler secret put APNS_KEY_ID --env production
     npx wrangler secret put APNS_PRIVATE_KEY --env production
     npx wrangler secret put APNS_BUNDLE_ID --env production
     ```

## Background Behavior vs Android

| Mode | Android | iOS |
|---|---|---|
| Active foreground tunnel | Yes | Yes (primary, 100% reliable; optional *Keep screen awake*) |
| Arbitrary background FGS | `dataSync` / `specialUse` | Not permitted by iOS |
| Short background drain | Yes | `beginBackgroundTask` (~25–30 s), then clean disconnect (`N-02`) |
| Push wake | FCM HTTP v1 | Direct APNs HTTP/2 (best-effort; blocked after user swipe-quit) |
| WASM engine | Cranelift (Pulley switchable) | Pulley (`pulley64`) forced, no `PROT_EXEC` (W^X compliant) |
| Key storage | StrongBox / TEE Keystore | Secure Enclave / Keychain (`ThisDeviceOnly`, no iCloud sync) |
| Backup | `allowBackup="false"` | `isExcludedFromBackup = true` on `yadori-core/` |

## Installing Plugins (`.yadori`)

- Open **Plugins → Install / Update (.yadori)** to pick a signed `.yadori` file via the Files picker, or open/AirDrop a `.yadori` file directly into Yadori.
- A signed `hello.yadori` sample plugin is bundled inside the app and installed into the `default` profile on first launch.
