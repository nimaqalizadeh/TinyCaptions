import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import transcriptFormat from "../../src-tauri/tests/fixtures/transcript_format.json";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";
import {
  DEFAULT_SETTINGS,
  EMPTY_TRANSCRIPT,
  type TranscriptTurn,
} from "../bridge/types";
import { formatTranscriptForCopy } from "../utils/formatTranscript";

describe("Session Archive settings, status feedback, and Copy Transcript", () => {
  it("copies formatted chronological Others/You Transcript to clipboard during and after a Session with brief confirmation", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      localSourceEnabled: true,
      localSource: "RODE NT-USB",
    };

    render(<App bridge={bridge} />);

    // Copy Transcript is disabled when there is no speech yet
    const copyButton = await screen.findByRole("button", {
      name: /copy transcript/i,
    });
    expect(copyButton).toBeDisabled();

    await user.click(screen.getByRole("button", { name: /start session/i }));

    act(() => {
      bridge.emitTranscriptUpdate({
        ...EMPTY_TRANSCRIPT,
        othersLive: "Next up is",
        othersPartial: "Next up is",
        youLive: "Thanks for hosting.",
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "Welcome everyone to the sprint review.",
            start: 0.4,
            end: 2.3,
            words: [],
          },
          {
            id: 2,
            speaker: "You",
            text: "Thanks for hosting.",
            start: 2.5,
            end: 3.4,
            words: [],
          },
        ],
      });
    });

    expect(copyButton).toBeEnabled();
    await user.click(copyButton);

    expect(bridge.copiedTexts).toHaveLength(1);
    const copiedDuring = bridge.copiedTexts[0];
    expect(copiedDuring).toContain(
      "**[00:00] Others:** Welcome everyone to the sprint review."
    );
    expect(copiedDuring).toContain("**[00:02] You:** Thanks for hosting.");
    expect(copiedDuring).toContain("Others: Next up is");
    // Must not duplicate already committed Others text
    expect(
      copiedDuring.split("Welcome everyone to the sprint review.").length - 1
    ).toBe(1);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: /copied/i })).toBeInTheDocument();
    });

    // Stop Session and verify Copy Transcript still works after Session ends
    await user.click(screen.getByRole("button", { name: /stop session/i }));
    act(() => {
      bridge.emitTranscriptUpdate({
        ...EMPTY_TRANSCRIPT,
        othersLive: "Welcome everyone to the sprint review.",
        youLive: "Thanks for hosting.",
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "Welcome everyone to the sprint review.",
            start: 0.4,
            end: 2.3,
            words: [],
          },
          {
            id: 2,
            speaker: "You",
            text: "Thanks for hosting.",
            start: 2.5,
            end: 3.4,
            words: [],
          },
        ],
      });
    });

    const copyBtnAfter = screen.getByRole("button", {
      name: /copy transcript|copied/i,
    });
    await user.click(copyBtnAfter);

    expect(bridge.copiedTexts).toHaveLength(2);
    expect(bridge.copiedTexts[1]).toBe(
      "**[00:00] Others:** Welcome everyone to the sprint review.\n\n**[00:02] You:** Thanks for hosting."
    );
  });

  it("updates Session Archive folder and Save Audio WAV toggle in Settings", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const folderInput = await screen.findByLabelText(/session archive folder/i);
    expect(folderInput).toHaveValue(DEFAULT_SETTINGS.archiveDir);

    const wavToggle = screen.getByLabelText(/save audio wav/i);
    expect(wavToggle).toBeChecked();

    await user.clear(folderInput);
    await user.type(folderInput, "/Users/test/Work Meetings");
    await user.tab();

    expect(folderInput).toHaveValue("/Users/test/Work Meetings");
    expect(bridge.settings.archiveDir).toBe("/Users/test/Work Meetings");

    await user.click(wavToggle);
    expect(wavToggle).not.toBeChecked();
    expect(bridge.settings.saveAudioWav).toBe(false);
  });

  it("displays saved Session Archive status on Stop and surfaces archive write errors cleanly", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.nextStopArchive = {
      directory: "/Users/test/Documents/TinyCaptions/2026-01-01_13-45-20",
      markdownPath:
        "/Users/test/Documents/TinyCaptions/2026-01-01_13-45-20/transcript.md",
      jsonPath:
        "/Users/test/Documents/TinyCaptions/2026-01-01_13-45-20/transcript.json",
      audioPath:
        "/Users/test/Documents/TinyCaptions/2026-01-01_13-45-20/audio.wav",
    };

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /start session/i }));
    await user.click(screen.getByRole("button", { name: /stop session/i }));

    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(
        /saved.*2026-01-01_13-45-20/i
      );
    });

    // Simulate an archive error emitted from backend
    act(() => {
      bridge.emitSessionStatus({
        state: "error",
        remoteSource: null,
        localSource: null,
        error: "Failed to create Session Archive directory: permission denied",
        lastArchive: null,
      });
    });

    expect(screen.getByText(/failed to create session archive/i)).toBeInTheDocument();
  });

  it("copies turns in the same Markdown the Session Archive saves", () => {
    expect(
      formatTranscriptForCopy({
        ...EMPTY_TRANSCRIPT,
        turns: transcriptFormat.turns as TranscriptTurn[],
      })
    ).toBe(transcriptFormat.markdown);
  });

  it("clears the previous Transcript when a Session starts from the menu bar or a shortcut", async () => {
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);
    act(() => {
      bridge.emitTranscriptUpdate({
        ...EMPTY_TRANSCRIPT,
        othersLive: "Words from the last meeting",
        othersPartial: "Words from the last meeting",
      });
    });
    expect(screen.getByText("Words from the last meeting")).toBeInTheDocument();

    await act(async () => {
      await bridge.startSession();
    });

    expect(
      screen.queryByText("Words from the last meeting")
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /copy transcript/i })
    ).toBeDisabled();
  });
});
