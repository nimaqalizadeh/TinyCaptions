# Bundle TinyASR English model weights with the application

We will bundle the TinyASR speech model (`en-ru-uk.tzf`), Silero VAD (`silero_vad.onnx`), and paragraph formatter (`tinypar.tpar`) directly inside the application package (~34 MiB compressed) rather than downloading them at runtime. This guarantees zero-network, offline-first operation from the very first run and removes runtime dependency on Hugging Face availability. Binary model files stay gitignored in the repository and are fetched reproducibly by a build script (`scripts/fetch-models.sh`) before packaging into the app bundle. Note that Telegram's TinyASR does not ship an English-only pack—English is packaged inside `en-ru-uk.tzf`, and locking the session language to `"en"` restricts recognition to English.

## Considered Options

- **Auto-download on first launch via `models.json`**: Rejected because offline-first, ready-to-run packaging is preferred over a smaller installer.
- **Commit binary weights directly to Git / Git LFS**: Rejected to keep repository clones fast and lightweight while still shipping a self-contained app bundle.
- **Manual user-supplied model folder**: Rejected to avoid extra setup friction.
