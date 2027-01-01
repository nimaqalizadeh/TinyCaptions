import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";
import { DEFAULT_SETTINGS } from "../bridge/types";

describe("Caption Overlay View Modes, Snap Presets, Click-Through Lock & Screen Share", () => {
  it("switches between Compact Bar, Transcript Sidebar, and Mini Pill and restores persisted View Mode on launch", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
      sidebarDock: "left",
    };

    render(<App bridge={bridge} />);

    // Restores persisted Transcript Sidebar View Mode & dock side on launch
    await waitFor(() => {
      expect(
        screen.getByRole("region", { name: /caption overlay/i })
      ).toHaveAttribute("data-view-mode", "transcriptSidebar");
    });
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toHaveAttribute("data-sidebar-dock", "left");

    // Switch to Mini Pill
    await user.click(screen.getByRole("button", { name: /mini pill/i }));
    expect(bridge.setViewModeCalls).toEqual(["miniPill"]);
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toHaveAttribute("data-view-mode", "miniPill");

    // Mini Pill exposes listening indicator and Expand button returning to previous View Mode
    expect(screen.getByRole("button", { name: /expand/i })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /expand/i }));
    expect(bridge.setViewModeCalls).toEqual(["miniPill", "transcriptSidebar"]);
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toHaveAttribute("data-view-mode", "transcriptSidebar");

    // Switch to Compact Bar
    await user.click(screen.getByRole("button", { name: /compact bar/i }));
    expect(bridge.setViewModeCalls).toEqual([
      "miniPill",
      "transcriptSidebar",
      "compactBar",
    ]);
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toHaveAttribute("data-view-mode", "compactBar");
  });

  it("renders scrollable chronologically interleaved Others and You history in Transcript Sidebar and switches left/right dock", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    await user.click(
      screen.getByRole("button", { name: /transcript sidebar/i })
    );

    act(() => {
      bridge.emitTranscriptUpdate({
        othersLive: "Let's check the rollout plan",
        youLive: "Sounds good to me",
        turns: [
          {
            id: 2,
            speaker: "You",
            text: "Yes, BlackHole 2ch is connected.",
            start: 4.5,
            end: 6.2,
            words: [],
          },
          {
            id: 1,
            speaker: "Others",
            text: "Can everyone hear me okay?",
            start: 1.0,
            end: 3.1,
            words: [],
          },
          {
            id: 3,
            speaker: "Others",
            text: "Great, let's get started.",
            start: 7.0,
            end: 8.8,
            words: [],
          },
        ],
      });
    });

    const history = screen.getByRole("log", { name: /transcript history/i });
    const items = history.querySelectorAll("[data-turn-id]");
    expect(items).toHaveLength(3);
    // Ordered chronologically by start time (id 1 -> id 2 -> id 3)
    expect(items[0]).toHaveTextContent("Others");
    expect(items[0]).toHaveTextContent("Can everyone hear me okay?");
    expect(items[1]).toHaveTextContent("You");
    expect(items[1]).toHaveTextContent("Yes, BlackHole 2ch is connected.");
    expect(items[2]).toHaveTextContent("Others");
    expect(items[2]).toHaveTextContent("Great, let's get started.");

    // Dock left and right
    await user.click(screen.getByRole("button", { name: /dock left/i }));
    expect(bridge.setSidebarDockCalls).toEqual(["left"]);
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toHaveAttribute("data-sidebar-dock", "left");

    await user.click(screen.getByRole("button", { name: /dock right/i }));
    expect(bridge.setSidebarDockCalls).toEqual(["left", "right"]);
    expect(
      screen.getByRole("region", { name: /caption overlay/i })
    ).toHaveAttribute("data-sidebar-dock", "right");
  });

  it("invokes all six Compact Bar snap presets through BackendBridge and reflects active preset", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /^snap bottom$/i }));
    await user.click(screen.getByRole("button", { name: /^snap top$/i }));
    await user.click(screen.getByRole("button", { name: /^snap top left$/i }));
    await user.click(
      screen.getByRole("button", { name: /^snap top right$/i })
    );
    await user.click(
      screen.getByRole("button", { name: /^snap bottom left$/i })
    );
    await user.click(
      screen.getByRole("button", { name: /^snap bottom right$/i })
    );

    expect(bridge.snapWindowCalls).toEqual([
      "bottom",
      "top",
      "topLeft",
      "topRight",
      "bottomLeft",
      "bottomRight",
    ]);
    expect(
      screen.getByRole("button", { name: /^snap bottom right$/i })
    ).toHaveAttribute("aria-pressed", "true");
  });

  it("toggles Lock (click-through) via BackendBridge, shows unlock guidance, and unlocks via external event or button", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    const overlay = screen.getByRole("region", { name: /caption overlay/i });
    expect(overlay).toHaveAttribute("data-locked", "false");

    await user.click(screen.getByRole("button", { name: /^lock$/i }));

    expect(bridge.setClickThroughCalls).toEqual([true]);
    expect(overlay).toHaveAttribute("data-locked", "true");
    expect(screen.getByText(/click-through locked/i)).toBeInTheDocument();

    // Unlock externally (e.g. from menu bar tray / global shortcut)
    act(() => {
      bridge.emitClickThroughChanged(false);
    });
    expect(overlay).toHaveAttribute("data-locked", "false");

    // Re-lock and unlock via Unlock button affordance
    await user.click(screen.getByRole("button", { name: /^lock$/i }));
    expect(overlay).toHaveAttribute("data-locked", "true");
    await user.click(screen.getByRole("button", { name: /^unlock$/i }));
    expect(bridge.setClickThroughCalls).toEqual([true, true, false]);
    expect(overlay).toHaveAttribute("data-locked", "false");
  });

  it("enables Hide from Screen Share by default and lets the user toggle it in Settings", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /settings/i }));

    const screenShareToggle = screen.getByLabelText(
      /hide from screen share/i
    ) as HTMLInputElement;
    expect(screenShareToggle).toBeChecked();

    await user.click(screenShareToggle);
    expect(bridge.setContentProtectedCalls).toEqual([false]);
    expect(bridge.settings.hideFromScreenShare).toBe(false);
    expect(screenShareToggle).not.toBeChecked();

    await user.click(screenShareToggle);
    expect(bridge.setContentProtectedCalls).toEqual([false, true]);
    expect(bridge.settings.hideFromScreenShare).toBe(true);
    expect(screenShareToggle).toBeChecked();
  });

  it("never duplicates committed turns in Transcript Sidebar when live slots hold the latest committed turn or partial", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    await user.click(
      screen.getByRole("button", { name: /transcript sidebar/i })
    );

    act(() => {
      bridge.emitTranscriptUpdate({
        othersLive: "Second remote sentence.",
        youLive: "First local reply.",
        othersPartial: "Third remote in progress",
        youPartial: "",
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "First remote sentence.",
            start: 0.5,
            end: 2.0,
            words: [],
          },
          {
            id: 2,
            speaker: "You",
            text: "First local reply.",
            start: 2.2,
            end: 3.4,
            words: [],
          },
          {
            id: 3,
            speaker: "Others",
            text: "Second remote sentence.",
            start: 4.0,
            end: 5.5,
            words: [],
          },
        ],
      });
    });

    const history = screen.getByRole("log", { name: /transcript history/i });
    expect(history.querySelectorAll("[data-turn-id]")).toHaveLength(3);
    // Committed turns appear exactly once (never duplicated at the bottom)
    expect(screen.getAllByText("First remote sentence.")).toHaveLength(1);
    expect(screen.getAllByText("First local reply.")).toHaveLength(1);
    expect(screen.getAllByText("Second remote sentence.")).toHaveLength(1);
    // Only uncommitted partial appears at the bottom
    expect(screen.getAllByText("Third remote in progress")).toHaveLength(1);
  });

  it("updates Compact Bar live slot to the newest turn/partial after multiple turns", async () => {
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    act(() => {
      bridge.emitTranscriptUpdate({
        othersLive: "Newest live phrase right now",
        youLive: "",
        othersPartial: "Newest live phrase right now",
        youPartial: "",
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "Old first turn from minutes ago.",
            start: 0.5,
            end: 2.5,
            words: [],
          },
          {
            id: 2,
            speaker: "Others",
            text: "Old second turn from earlier.",
            start: 3.0,
            end: 5.0,
            words: [],
          },
        ],
      });
    });

    const othersSlot = screen.getByLabelText(/others live captions/i);
    expect(othersSlot).toHaveTextContent("Newest live phrase right now");
    expect(othersSlot).not.toHaveTextContent("Old first turn from minutes ago.");
  });

  it("exposes a Hide button in the hover toolbar that hides the overlay without stopping an active Session", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    render(<App bridge={bridge} />);

    await user.click(screen.getByRole("button", { name: /start session/i }));
    expect(screen.getByText(/listening/i)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /^hide$/i }));

    expect(bridge.setOverlayVisibleCalls).toEqual([false]);
    expect(bridge.stopCalls).toBe(0);
    expect(screen.getByText(/listening/i)).toBeInTheDocument();
  });
});
