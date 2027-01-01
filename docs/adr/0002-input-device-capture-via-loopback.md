# Capture meeting audio via standard input devices (BlackHole loopback + local mic)

We will capture meeting audio through standard cross-platform audio input capture (`cpal`)—reading remote participants from a virtual loopback **Remote Source** (defaulting to `BlackHole 2ch`) and optionally reading the user's own voice from a selectable **Local Source** (system default input, USB mic, or wired hands-free)—instead of macOS-specific Core Audio Process Taps or ScreenCaptureKit. The user's existing `Multi-Output Device` + `BlackHole 2ch` setup already routes Chrome and Floorp audio reliably, avoids macOS System Audio / Screen Recording permission prompts, supports any plugged-in microphone or wired hands-free dynamically, and keeps the audio ingestion layer portable to Windows and Linux later.

## Considered Options

- **macOS Core Audio Process Tap / ScreenCaptureKit**: Rejected for v1 because it is macOS-only and adds extra OS permission friction, though it can be added later as an optional platform enhancement (e.g., to support Bluetooth headphones without Audio MIDI Setup).
