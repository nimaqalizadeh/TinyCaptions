import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";
import { DEFAULT_SETTINGS } from "../bridge/types";

describe("Dual-channel Compact Bar live slots & Audio Source errors", () => {
  it("renders separate labeled Others and You live slots so You speech never overwrites Others", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      localSourceEnabled: true,
      localSource: "RODE NT-USB",
      showYouInCompactBar: true,
    };

    render(<App bridge={bridge} />);

    await waitFor(() => {
      expect(screen.getByLabelText(/you live captions/i)).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /start/i }));

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 1,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "Let's review the release checklist.",
        youLive: "",
        othersPartial: "Let's review the release checklist.",
        youPartial: "",
      });
    });

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 2,
        removedTurnIds: [],
        addedTurns: [
          {
            id: 1,
            speaker: "Others",
            text: "Let's review the release checklist.",
            start: 0.4,
            end: 2.1,
          },
          {
            id: 2,
            speaker: "You",
            text: "Sounds good, I am ready.",
            start: 1.5,
            end: 2.8,
          },
        ],
        othersLive: "Let's review the release checklist.",
        youLive: "Sounds good, I am ready.",
        othersPartial: "",
        youPartial: "",
      });
    });

    const othersSlot = screen.getByLabelText(/others live captions/i);
    const youSlot = screen.getByLabelText(/you live captions/i);

    expect(othersSlot).toHaveTextContent("Others");
    expect(othersSlot).toHaveTextContent("Let's review the release checklist.");
    expect(othersSlot).not.toHaveTextContent("Sounds good, I am ready.");

    expect(youSlot).toHaveTextContent("You");
    expect(youSlot).toHaveTextContent("Sounds good, I am ready.");
    expect(youSlot).not.toHaveTextContent("Let's review the release checklist.");
  });

  it("quick toggle hides the You slot in Compact Bar while still receiving You updates and persists the setting", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      localSourceEnabled: true,
      localSource: "RODE NT-USB",
      showYouInCompactBar: true,
    };

    render(<App bridge={bridge} />);

    await waitFor(() => {
      expect(screen.getByLabelText(/you live captions/i)).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /start/i }));

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 1,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "Remote speaker is talking.",
        youLive: "Initial local remark.",
        othersPartial: "Remote speaker is talking.",
        youPartial: "Initial local remark.",
      });
    });

    // Click quick toggle to hide You in Compact Bar
    const toggleYouBtn = screen.getByRole("button", { name: /hide you/i });
    await user.click(toggleYouBtn);

    expect(screen.queryByLabelText(/you live captions/i)).not.toBeInTheDocument();
    expect(screen.getByLabelText(/others live captions/i)).toHaveTextContent(
      "Remote speaker is talking."
    );
    expect(bridge.settings.showYouInCompactBar).toBe(false);

    // Backend continues transcribing You while hidden in Compact Bar
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 2,
        removedTurnIds: [],
        addedTurns: [
          {
            id: 1,
            speaker: "You",
            text: "Updated local remark while hidden.",
            start: 3.0,
            end: 4.5,
          },
        ],
        othersLive: "Remote speaker is talking.",
        youLive: "Updated local remark while hidden.",
        othersPartial: "Remote speaker is talking.",
        youPartial: "",
      });
    });

    expect(screen.queryByLabelText(/you live captions/i)).not.toBeInTheDocument();

    // Re-show You slot and verify the latest You text was preserved
    await user.click(screen.getByRole("button", { name: /show you/i }));
    expect(screen.getByLabelText(/you live captions/i)).toHaveTextContent(
      "Updated local remark while hidden."
    );
    expect(bridge.settings.showYouInCompactBar).toBe(true);
  });

  it("surfaces mid-session Audio Source disconnect errors without crashing and lets user switch Audio Source", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.audioSources = [
      { name: "BlackHole 2ch", isDefault: false },
      { name: "Backup Loopback", isDefault: false },
      { name: "RODE NT-USB", isDefault: true },
    ];
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      localSourceEnabled: true,
      localSource: "RODE NT-USB",
      showYouInCompactBar: true,
    };

    render(<App bridge={bridge} />);
    await waitFor(() => {
      expect(screen.getByLabelText(/you live captions/i)).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /start/i }));

    // Mid-session Local Source disconnect: status shows error, Others continues
    act(() => {
      bridge.emitSessionStatus({
        state: "listening",
        remoteSource: "BlackHole 2ch",
        localSource: "RODE NT-USB",
        error: "Local Source RODE NT-USB: device disconnected",
      });
    });

    expect(screen.getByRole("status")).toHaveTextContent(
      "Local Source RODE NT-USB: device disconnected"
    );

    // Mid-session Remote Source disconnect transitions to Error
    act(() => {
      bridge.emitSessionStatus({
        state: "error",
        remoteSource: "BlackHole 2ch",
        localSource: "RODE NT-USB",
        error: "Remote Source BlackHole 2ch: stream disconnected",
      });
    });

    expect(screen.getByRole("status")).toHaveTextContent(
      "Remote Source BlackHole 2ch: stream disconnected"
    );

    // User opens Settings, picks Backup Loopback, and starts a new Session cleanly
    await user.click(screen.getByRole("button", { name: /settings/i }));
    const remoteSelect = screen.getByLabelText(/^remote source$/i);
    await user.selectOptions(remoteSelect, "Backup Loopback");

    await user.click(screen.getByRole("button", { name: /start/i }));

    expect(bridge.startCalls.at(-1)?.remoteSource).toBe("Backup Loopback");
    expect(screen.getByText(/listening/i)).toBeInTheDocument();
  });
});
