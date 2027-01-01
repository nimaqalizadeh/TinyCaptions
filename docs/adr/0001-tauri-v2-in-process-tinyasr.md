# Use Tauri v2 with in-process Rust TinyASR

We are building the desktop application with Tauri v2 (Rust backend + lightweight webview UI) rather than a macOS-only native app or a pure-Rust GUI framework. Because `dkaraush/tinyasr` is natively a Rust library, Tauri lets the audio capture and speech recognition pipeline run directly in-process with zero FFI/IPC serialization overhead, while giving us a cross-platform, easily styled floating caption overlay for macOS first and Windows/Linux later.

## Considered Options

- **Pure Rust native GUI (`egui` / `iced`)**: Rejected because translucent, frameless, always-on-top caption overlays with crisp typography and smooth auto-scroll require significantly more custom platform styling work.
- **Native macOS Swift/SwiftUI linking `libtinyasr.a`**: Rejected because cross-platform support is planned after macOS, and a Swift UI would need a full rewrite for other operating systems.
