import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";
import { DEFAULT_SETTINGS, DEFAULT_SHORTCUTS } from "../bridge/types";

describe("Menu Bar Tray & Configurable Global Keyboard Shortcuts", () => {
  it("displays, updates, and persists global keyboard shortcuts in Settings with clear validation feedback on conflict", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();

    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const toggleSessionInput = screen.getByLabelText(
      /start\/stop session shortcut/i
    ) as HTMLInputElement;
    const toggleOverlayInput = screen.getByLabelText(
      /show\/hide caption overlay shortcut/i
    ) as HTMLInputElement;
    const toggleMiniPillInput = screen.getByLabelText(
      /toggle mini pill shortcut/i
    ) as HTMLInputElement;
    const unlockClickThroughInput = screen.getByLabelText(
      /unlock click-through shortcut/i
    ) as HTMLInputElement;

    expect(toggleSessionInput.value).toBe(DEFAULT_SHORTCUTS.toggleSession);
    expect(toggleOverlayInput.value).toBe(DEFAULT_SHORTCUTS.toggleOverlay);
    expect(toggleMiniPillInput.value).toBe(DEFAULT_SHORTCUTS.toggleMiniPill);
    expect(unlockClickThroughInput.value).toBe(
      DEFAULT_SHORTCUTS.unlockClickThrough
    );

    // Customize all shortcuts and apply
    await user.clear(toggleSessionInput);
    await user.type(toggleSessionInput, "CommandOrControl+Alt+L");
    await user.clear(toggleOverlayInput);
    await user.type(toggleOverlayInput, "CommandOrControl+Alt+H");
    await user.clear(toggleMiniPillInput);
    await user.type(toggleMiniPillInput, "CommandOrControl+Alt+M");
    await user.clear(unlockClickThroughInput);
    await user.type(unlockClickThroughInput, "CommandOrControl+Alt+U");

    await user.click(screen.getByRole("button", { name: /apply shortcuts/i }));

    await waitFor(() => {
      expect(bridge.updateShortcutsCalls).toHaveLength(1);
    });
    expect(bridge.settings.shortcuts).toEqual({
      toggleSession: "CommandOrControl+Alt+L",
      toggleOverlay: "CommandOrControl+Alt+H",
      toggleMiniPill: "CommandOrControl+Alt+M",
      unlockClickThrough: "CommandOrControl+Alt+U",
    });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    // Simulate OS conflict / invalid shortcut rejection
    bridge.updateShortcutsError =
      "Shortcut conflict: CommandOrControl+Alt+L is already in use.";

    await user.clear(toggleOverlayInput);
    await user.type(toggleOverlayInput, "CommandOrControl+Alt+L");
    await user.click(screen.getByRole("button", { name: /apply shortcuts/i }));

    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(/shortcut conflict/i);
    });
    // Previously saved shortcuts remain intact
    expect(bridge.settings.shortcuts.toggleOverlay).toBe(
      "CommandOrControl+Alt+H"
    );
  });

  it("synchronizes listening, overlay visibility without stopping Session, Mini Pill toggle, and Open Settings from tray and global shortcut events", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
    };

    render(<App bridge={bridge} />);

    const overlay = screen.getByRole("region", { name: /caption overlay/i });
    await waitFor(() => {
      expect(overlay).toHaveAttribute("data-view-mode", "transcriptSidebar");
    });
    expect(overlay).toHaveAttribute("data-overlay-visible", "true");

    // Tray or Cmd+Shift+L starts Session
    act(() => {
      bridge.emitSessionStatus({
        state: "listening",
        remoteSource: "BlackHole 2ch",
        localSource: null,
        error: null,
      });
    });
    expect(screen.getByText(/listening/i)).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /stop session/i })
    ).toBeInTheDocument();

    // Tray or Cmd+Shift+H hides Caption Overlay without stopping the active Session
    act(() => {
      bridge.emitOverlayVisibilityChanged(false);
    });
    expect(overlay).toHaveAttribute("data-overlay-visible", "false");
    expect(bridge.stopCalls).toBe(0);
    expect(screen.getByText(/listening/i)).toBeInTheDocument();

    // Transcript continues capturing while hidden
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 0,
        revision: 1,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "Background capture keeps running",
        othersPartial: "Background capture keeps running",
        youLive: "",
        youPartial: "",
      });
    });

    // Show Caption Overlay again
    act(() => {
      bridge.emitOverlayVisibilityChanged(true);
    });
    expect(overlay).toHaveAttribute("data-overlay-visible", "true");
    expect(
      screen.getByText(/background capture keeps running/i)
    ).toBeInTheDocument();

    // Tray or global shortcut toggles Mini Pill mode
    act(() => {
      bridge.emitSettingsChanged({
        ...bridge.settings,
        viewMode: "miniPill",
      });
    });
    await waitFor(() => {
      expect(
        screen.getByRole("region", { name: /caption overlay/i })
      ).toHaveAttribute("data-view-mode", "miniPill");
    });
    expect(screen.getByRole("button", { name: /expand/i })).toBeInTheDocument();

    // Expand returns to prior Transcript Sidebar View Mode
    await user.click(screen.getByRole("button", { name: /expand/i }));
    await waitFor(() => {
      expect(
        screen.getByRole("region", { name: /caption overlay/i })
      ).toHaveAttribute("data-view-mode", "transcriptSidebar");
    });

    // Tray "Settings…" opens the Settings drawer and refreshes Audio Sources
    act(() => {
      bridge.emitOpenSettingsRequested();
    });
    await waitFor(() => {
      expect(
        screen.getByRole("region", { name: /settings/i })
      ).toBeInTheDocument();
    });
    expect(bridge.listAudioSourcesCalls).toBeGreaterThanOrEqual(1);
  });
});
