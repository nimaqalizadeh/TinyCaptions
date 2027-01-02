import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";

describe("Caption Overlay Compact Bar", () => {
  it("launches idle without starting capture and exposes a Start Session control", () => {
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    expect(bridge.startCalls).toHaveLength(0);
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /start/i })
    ).toBeInTheDocument();
    expect(screen.getByText(/idle/i)).toBeInTheDocument();
  });

  it("starts a Session, renders live Others captions with uniform styling and constant opacity during silence, and stops cleanly", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    const overlay = screen.getByRole("region", { name: /caption overlay/i });
    const initialBg = overlay.style.backgroundColor;

    await user.click(screen.getByRole("button", { name: /start/i }));

    expect(bridge.startCalls).toHaveLength(1);
    expect(screen.getByText(/listening/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /stop/i })).toBeInTheDocument();

    // Silence (no transcript events yet): background opacity remains constant
    expect(overlay.style.backgroundColor).toBe(initialBg);

    // Live Others caption update combining committed and partial text uniformly
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 1,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "Hello everyone, welcome to the meeting.",
        youLive: "",
        othersPartial: "Hello everyone, welcome to the meeting.",
        youPartial: "",
      });
    });

    const othersSlot = screen.getByLabelText(/others live captions/i);
    expect(othersSlot).toHaveTextContent(
      "Hello everyone, welcome to the meeting."
    );
    // Uniform styling: caption text is rendered as one plain text element with no italic/dimmed child spans
    const captionText = screen.getByText(
      "Hello everyone, welcome to the meeting."
    );
    expect(captionText.children).toHaveLength(0);
    expect(overlay.style.backgroundColor).toBe(initialBg);

    // Stop Session cleanly
    await user.click(screen.getByRole("button", { name: /stop/i }));

    expect(bridge.stopCalls).toBe(1);
    expect(screen.getByText(/idle/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /start/i })).toBeInTheDocument();
  });

  it("shows non-intrusive error feedback when starting a Session fails", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.startError = "Audio Source not found: BlackHole 2ch";
    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /start/i }));

    expect(screen.getByRole("status")).toHaveTextContent(
      "Audio Source not found: BlackHole 2ch"
    );
    expect(screen.getByRole("button", { name: /start/i })).toBeInTheDocument();
  });

  it("hydrates initial Session status on mount and disables the Start/Stop button while finalizing", async () => {
    const bridge = new FakeBackendBridge();
    bridge.emitSessionStatus({
      state: "listening",
      remoteSource: "BlackHole 2ch",
      localSource: null,
      error: null,
    });
    render(<App bridge={bridge} />);

    expect(await screen.findByText(/listening/i)).toBeInTheDocument();
    const stopBtn = screen.getByRole("button", { name: /stop session/i });
    expect(stopBtn).toBeEnabled();

    act(() => {
      bridge.emitSessionStatus({
        state: "finalizing",
        remoteSource: "BlackHole 2ch",
        localSource: null,
        error: null,
      });
    });

    expect(screen.getByText(/finalizing/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /start session/i })).toBeDisabled();
  });

  it("renders a subtle audio level indicator while listening and updates from audio-level events", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    // Not shown while idle
    expect(screen.queryByLabelText(/audio level/i)).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /start session/i }));

    const meter = screen.getByLabelText(/audio level/i);
    expect(meter).toBeInTheDocument();
    expect(meter).toHaveAttribute("data-others-level", "0.00");

    act(() => {
      bridge.emitAudioLevel({ others: 0.65, you: 0.25 });
    });

    expect(meter).toHaveAttribute("data-others-level", "0.65");
    expect(meter).toHaveAttribute("data-you-level", "0.25");

    await user.click(screen.getByRole("button", { name: /stop session/i }));
    expect(screen.queryByLabelText(/audio level/i)).not.toBeInTheDocument();
  });
});
