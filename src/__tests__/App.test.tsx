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
        othersLive: "Hello everyone, welcome to the meeting.",
        youLive: "",
        turns: [],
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
});
