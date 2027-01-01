# TinyCaptions

Real-time local English speech-to-text captions and meeting transcript capture running entirely on-device.

## Language

**Audio Source**:
A selectable system audio input device (virtual loopback, USB microphone, wired hands-free, or built-in mic) available to feed speech into a **Session**.
_Avoid_: Input, device, stream, mic

**Remote Source**:
The **Audio Source** carrying other meeting participants' speech (labeled `Others`), captured independently from the user's own voice.
_Avoid_: System audio, speaker audio, loopback

**Local Source**:
The optional **Audio Source** carrying the user's own speech (labeled `You`, such as a USB mic or wired hands-free), captured independently so it never interferes with remote captions.
_Avoid_: User mic, microphone, self channel

**Session**:
A single continuous live-listening run from start to stop that captures speech from the **Remote Source** and optional **Local Source**, updates the live **Transcript**, and writes a **Session Archive** when stopped.
_Avoid_: Meeting, recording, run

**Transcript**:
The chronological sequence of `Others` and `You` speech captured during a **Session**, shown live in the **Caption Overlay** and saved in the **Session Archive**.
_Avoid_: Transcription, log, notes

**Session Archive**:
The saved folder created automatically when a **Session** stops, containing the formatted timestamped **Transcript** (`transcript.md`, `transcript.json`) and optional mixed mono audio (`audio.wav`) for downstream summarization.
_Avoid_: Export, dump, output folder

**Caption Overlay**:
The floating, always-on-top on-screen window that displays the active **Transcript** in one of three **View Modes**.
_Avoid_: Box, popup, widget, HUD

**View Mode**:
The active layout of the **Caption Overlay**: **Compact Bar** (floating bottom/top/corner caption strip with separate `Others` and `You` live slots), **Transcript Sidebar** (docked left/right scrollable conversation history), or **Mini Pill** (compact status badge for screen sharing).
_Avoid_: Layout, state, panel

**Context Words**:
A user-configured list of names, acronyms, and domain terms supplied to a **Session** to bias recognition on noisy or low-quality audio.
_Avoid_: Dictionary, vocabulary, hints, prompts
