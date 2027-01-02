# Coding Standards

Judgement-call rules enforced during `/code-review`. Mechanical checks (TypeScript types, Rust clippy, Vitest, Cargo tests) are enforced by `just check`.

## State ownership & teardown

- **One Session teardown path:** Stop, Audio Source disconnect/error, and app quit (including Cmd+Q) all finish through the same Session archive and cleanup path so captured speech is preserved and temporary audio is removed.
- **Atomic settings updates:** Mutate persisted settings through `SettingsStore::modify` rather than unlocked read-modify-write sequences across callers.
- **Fault isolation on archiving:** Audio disk errors keep live captions running and still write both `transcript.md` and `transcript.json` cleanly, removing any partial `audio.wav`.

## Concurrency & IPC

- **Ordered event emission:** Serialize Transcript state mutations and event emission under one lock so concurrent `Others` and `You` workers deliver strictly contiguous revisions.
- **Coalesced frontend resync:** Coalesce in-flight snapshot recovery requests (`inFlight` + `needsResync`) instead of discarding responses by sequence number, and attach `.catch(...)` to every async IPC call.
- **Process-safe temp cleanup:** Hold the active-directory lock across scan-and-delete in shared cache/temp folders and skip directories owned by another live process.

## Testing seams

- Write tests at the two public seams (`AudioDeviceProvider` in Rust, `BackendBridge` in TypeScript) plus small unit tests for pure logic. Keep tests independent of internal buffers, thread names, or private helpers.

## Caption Overlay UI invariants

- Keep the Compact Bar controls header visually separated from scrollable caption slots, and enforce per-View-Mode minimum window sizes so resizing cannot collapse the window.
- Keep caption text crisp with no text shadows, no backdrop blur, and no speaker pill backgrounds. At `0%` (`< 5%`) background opacity, switch caption/label text to dark/black colors and preserve soft smoky button backgrounds for legibility.
