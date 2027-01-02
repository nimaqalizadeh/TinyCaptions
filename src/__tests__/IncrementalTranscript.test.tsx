import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { FakeBackendBridge } from "../bridge/FakeBackendBridge";
import {
  DEFAULT_SETTINGS,
  type TranscriptSnapshotPayload,
} from "../bridge/types";
import * as formatTranscript from "../utils/formatTranscript";

describe("Incremental Transcript updates, snapshot recovery, and lazy Copy formatting", () => {
  it("subscribes before requesting the initial snapshot, hydrates mid-Session state, and ignores already-applied revisions", async () => {
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
    };
    bridge.transcriptSnapshot = {
      sessionId: 3,
      revision: 2,
      turns: [
        {
          id: 1,
          speaker: "Others",
          text: "First turn before reload.",
          start: 1.0,
          end: 2.5,
        },
        {
          id: 2,
          speaker: "You",
          text: "Second turn before reload.",
          start: 3.0,
          end: 4.0,
        },
      ],
      othersLive: "First turn before reload.",
      youLive: "Second turn before reload.",
      othersPartial: "",
      youPartial: "",
    };

    const callOrder: string[] = [];
    const origSubscribe = bridge.onTranscriptUpdate.bind(bridge);
    const origSnapshot = bridge.getTranscriptSnapshot.bind(bridge);
    vi.spyOn(bridge, "onTranscriptUpdate").mockImplementation(async (handler) => {
      callOrder.push("subscribe");
      return origSubscribe(handler);
    });
    vi.spyOn(bridge, "getTranscriptSnapshot").mockImplementation(async () => {
      callOrder.push("snapshot");
      return origSnapshot();
    });

    render(<App bridge={bridge} />);

    await waitFor(() => {
      expect(screen.getByText("First turn before reload.")).toBeInTheDocument();
      expect(screen.getByText("Second turn before reload.")).toBeInTheDocument();
    });
    expect(callOrder).toEqual(["subscribe", "snapshot"]);

    // Duplicate/already-applied revision is ignored
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 3,
        revision: 2,
        removedTurnIds: [1],
        addedTurns: [],
        othersLive: "Should be ignored",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
    });
    expect(screen.getByText("First turn before reload.")).toBeInTheDocument();

    // Next sequential revision (3) is applied
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 3,
        revision: 3,
        removedTurnIds: [],
        addedTurns: [
          {
            id: 3,
            speaker: "Others",
            text: "Third turn after reload.",
            start: 5.0,
            end: 6.5,
          },
        ],
        othersLive: "Third turn after reload.",
        youLive: "Second turn before reload.",
        othersPartial: "",
        youPartial: "",
      });
    });
    expect(screen.getByText("Third turn after reload.")).toBeInTheDocument();
  });

  it("inserts a late-arriving earlier turn in chronological order and cleanly replaces turns on Stop reformat", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
    };

    render(<App bridge={bridge} />);
    await user.click(screen.getByRole("button", { name: /start session/i }));

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 1,
        removedTurnIds: [],
        addedTurns: [
          { id: 1, speaker: "Others", text: "first", start: 1.0, end: 2.0 },
          { id: 2, speaker: "Others", text: "third", start: 6.0, end: 7.0 },
        ],
        othersLive: "third",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
    });

    // Late-arriving You reply at t=3.5s belongs between id 1 and id 2
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 2,
        removedTurnIds: [],
        addedTurns: [
          { id: 3, speaker: "You", text: "second reply", start: 3.5, end: 4.5 },
        ],
        othersLive: "third",
        youLive: "second reply",
        othersPartial: "",
        youPartial: "",
      });
    });

    const history = screen.getByRole("log", { name: /transcript history/i });
    const beforeReformat = Array.from(
      history.querySelectorAll("[data-turn-id]")
    ).map((el) => el.textContent);
    expect(beforeReformat[0]).toContain("first");
    expect(beforeReformat[1]).toContain("second reply");
    expect(beforeReformat[2]).toContain("third");

    // Stop-time paragraph reformat replaces Others turns (1, 2) with formatted turns (4, 5)
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 3,
        removedTurnIds: [1, 2],
        addedTurns: [
          { id: 4, speaker: "Others", text: "First.", start: 1.0, end: 2.0 },
          { id: 5, speaker: "Others", text: "Third.", start: 6.0, end: 7.0 },
        ],
        othersLive: "Third.",
        youLive: "second reply",
        othersPartial: "",
        youPartial: "",
      });
    });

    const afterReformat = history.querySelectorAll("[data-turn-id]");
    expect(afterReformat).toHaveLength(3);
    expect(afterReformat[0]).toHaveTextContent("First.");
    expect(afterReformat[1]).toHaveTextContent("second reply");
    expect(afterReformat[2]).toHaveTextContent("Third.");
    expect(screen.queryByText(/^first$/)).not.toBeInTheDocument();
    expect(screen.queryByText(/^third$/)).not.toBeInTheDocument();
  });

  it("requests a snapshot and recovers the full Transcript on a revision gap or unknown Session", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
    };

    render(<App bridge={bridge} />);
    await user.click(screen.getByRole("button", { name: /start session/i }));

    const initialCalls = bridge.getTranscriptSnapshotCalls;

    // Prepare the authoritative backend snapshot that recovery will fetch
    bridge.transcriptSnapshot = {
      sessionId: 1,
      revision: 5,
      turns: [
        { id: 1, speaker: "Others", text: "Missed turn one.", start: 1.0, end: 2.0 },
        { id: 2, speaker: "You", text: "Missed turn two.", start: 3.0, end: 4.0 },
      ],
      othersLive: "Missed turn one.",
      youLive: "Missed turn two.",
      othersPartial: "",
      youPartial: "",
    };

    // Emit revision 5 directly (gap from 0 -> 5)
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 5,
        removedTurnIds: [],
        addedTurns: [
          { id: 2, speaker: "You", text: "Missed turn two.", start: 3.0, end: 4.0 },
        ],
        othersLive: "Missed turn one.",
        youLive: "Missed turn two.",
        othersPartial: "",
        youPartial: "",
      });
    });

    await waitFor(() => {
      expect(bridge.getTranscriptSnapshotCalls).toBe(initialCalls + 1);
      expect(screen.getByText("Missed turn one.")).toBeInTheDocument();
      expect(screen.getByText("Missed turn two.")).toBeInTheDocument();
    });

    // Now simulate an unknown Session (sessionId: 9, revision: 2)
    bridge.transcriptSnapshot = {
      sessionId: 9,
      revision: 2,
      turns: [
        { id: 1, speaker: "Others", text: "Recovered unknown session.", start: 0.5, end: 1.5 },
      ],
      othersLive: "Recovered unknown session.",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    };

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 9,
        revision: 2,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "Recovered unknown session.",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
    });

    await waitFor(() => {
      expect(bridge.getTranscriptSnapshotCalls).toBe(initialCalls + 2);
      expect(screen.getByText("Recovered unknown session.")).toBeInTheDocument();
      expect(screen.queryByText("Missed turn one.")).not.toBeInTheDocument();
    });
  });

  it("formats Copy Transcript lazily on click rather than on redraws", async () => {
    const user = userEvent.setup();
    const bridge = new FakeBackendBridge();
    const formatSpy = vi.spyOn(formatTranscript, "formatTranscriptForCopy");

    render(<App bridge={bridge} />);
    await user.click(screen.getByRole("button", { name: /start session/i }));

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 1,
        removedTurnIds: [],
        addedTurns: [
          {
            id: 1,
            speaker: "Others",
            text: "Agenda item one.",
            start: 2.0,
            end: 3.5,
          },
        ],
        othersLive: "And next",
        youLive: "",
        othersPartial: "And next",
        youPartial: "",
      });
      bridge.emitAudioLevel({ others: 0.4, you: 0.1 });
      bridge.emitAudioLevel({ others: 0.7, you: 0.2 });
    });

    const copyButton = screen.getByRole("button", { name: /copy transcript/i });
    expect(copyButton).toBeEnabled();
    // Formatting must NOT have been called during renders or audio-level redraws
    expect(formatSpy).not.toHaveBeenCalled();

    await user.click(copyButton);

    expect(formatSpy).toHaveBeenCalledTimes(1);
    expect(bridge.copiedTexts).toEqual([
      "**[00:02] Others:** Agenda item one.\n\nOthers: And next",
    ]);

    formatSpy.mockRestore();
  });

  it("coalesces rapid gap updates while a snapshot request is in flight without discarding recovery", async () => {
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
    };

    render(<App bridge={bridge} />);
    await waitFor(() => {
      expect(bridge.getTranscriptSnapshotCalls).toBe(1);
    });

    const pending: Array<{
      resolve: (snapshot: TranscriptSnapshotPayload) => void;
      reject: (err: unknown) => void;
    }> = [];
    const snapshotSpy = vi
      .spyOn(bridge, "getTranscriptSnapshot")
      .mockImplementation(
        () =>
          new Promise<TranscriptSnapshotPayload>((resolve, reject) => {
            pending.push({ resolve, reject });
          })
      );

    // Emit multiple rapid gap updates while the first snapshot request is still pending
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 5,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 6,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 7,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
    });

    // Only one snapshot request should be in flight; extra gaps coalesce
    expect(snapshotSpy).toHaveBeenCalledTimes(1);
    expect(pending).toHaveLength(1);

    // Resolving the first snapshot must apply it (not discard it) and issue one follow-up
    await act(async () => {
      pending[0].resolve({
        sessionId: 1,
        revision: 5,
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "Recovered at rev 5.",
            start: 1.0,
            end: 2.0,
          },
        ],
        othersLive: "Recovered at rev 5.",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(screen.getByText("Recovered at rev 5.")).toBeInTheDocument();
      expect(snapshotSpy).toHaveBeenCalledTimes(2);
    });

    // Resolve the single coalesced follow-up snapshot
    await act(async () => {
      pending[1].resolve({
        sessionId: 1,
        revision: 7,
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "Recovered at rev 5.",
            start: 1.0,
            end: 2.0,
          },
          {
            id: 2,
            speaker: "You",
            text: "Recovered at rev 7.",
            start: 3.0,
            end: 4.0,
          },
        ],
        othersLive: "Recovered at rev 5.",
        youLive: "Recovered at rev 7.",
        othersPartial: "",
        youPartial: "",
      });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(screen.getByText("Recovered at rev 7.")).toBeInTheDocument();
    });
    expect(snapshotSpy).toHaveBeenCalledTimes(2);
  });

  it("handles snapshot IPC rejection cleanly and allows subsequent recovery", async () => {
    const bridge = new FakeBackendBridge();
    bridge.settings = {
      ...DEFAULT_SETTINGS,
      viewMode: "transcriptSidebar",
    };

    render(<App bridge={bridge} />);
    await waitFor(() => {
      expect(bridge.getTranscriptSnapshotCalls).toBe(1);
    });

    const snapshotSpy = vi
      .spyOn(bridge, "getTranscriptSnapshot")
      .mockRejectedValueOnce(new Error("IPC temporarily unavailable"))
      .mockResolvedValueOnce({
        sessionId: 1,
        revision: 6,
        turns: [
          {
            id: 1,
            speaker: "Others",
            text: "Recovered after rejection.",
            start: 1.0,
            end: 2.0,
          },
        ],
        othersLive: "Recovered after rejection.",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });

    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 5,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
    });

    await waitFor(() => {
      expect(snapshotSpy).toHaveBeenCalledTimes(1);
    });

    // Next gap update should be able to request a snapshot again (snapshotInFlight reset)
    act(() => {
      bridge.emitTranscriptUpdate({
        sessionId: 1,
        revision: 6,
        removedTurnIds: [],
        addedTurns: [],
        othersLive: "",
        youLive: "",
        othersPartial: "",
        youPartial: "",
      });
    });

    await waitFor(() => {
      expect(snapshotSpy).toHaveBeenCalledTimes(2);
      expect(
        screen.getByText("Recovered after rejection.")
      ).toBeInTheDocument();
    });
  });
});
