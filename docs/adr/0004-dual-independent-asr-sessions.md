# Run two independent TinyASR sessions sharing one loaded model

We will run two independent `tinyasr::Session` instances in parallel—one for the **Remote Source** (`Others`) and one for the **Local Source** (`You`)—sharing a single immutable, read-only `tinyasr::Models` instance in RAM (~120 MiB total), rather than mixing both audio feeds into a single `Aggregate Device` stream. This guarantees that the user's own speech never interrupts, overwrites, or corrupts remote speakers' live captions, and produces cleanly attributed `Others:` / `You:` dialogue for downstream LLM summarization without needing a separate speaker diarization model.

## Considered Options

- **Single mixed `Aggregate Device` stream**: Rejected because overlapping speech interferes with recognition, live captions mix the user's own voice with remote speakers, and the saved transcript loses `Others` vs. `You` attribution.
- **Single stream + speaker diarization model**: Rejected because it adds extra model weight, latency, and error-prone clustering when macOS already provides clean hardware-level separation between `BlackHole 2ch` and the local microphone.

## Consequences

- Uses two recognition pipelines when the **Local Source** is enabled (well within the 6-core Intel i7-8750H's budget, and configurable with a quick toggle to disable local capture when not needed).
- Works cleanest with headphones or a wired hands-free; using open laptop speakers can cause acoustic bleed from remote audio into the local microphone.
- Saved `audio.wav` mixes both 16 kHz feeds into a single mono WAV for universal player and audio-LLM compatibility, while `transcript.md` and `transcript.json` preserve exact `Others` / `You` separation.
