import { describe, expect, it } from "vitest";
import {
  EMPTY_TRANSCRIPT,
  type TranscriptSnapshotPayload,
  type TranscriptUpdatePayload,
} from "../bridge/types";
import {
  applyTranscriptSnapshot,
  applyTranscriptUpdate,
} from "../utils/transcriptReducer";

function makeUpdate(
  overrides: Partial<TranscriptUpdatePayload> & {
    sessionId: number;
    revision: number;
  }
): TranscriptUpdatePayload {
  return {
    removedTurnIds: [],
    addedTurns: [],
    othersLive: "",
    youLive: "",
    othersPartial: "",
    youPartial: "",
    ...overrides,
  };
}

describe("transcriptReducer", () => {
  it("starts a new Session cleanly at revision 0 and clears previous turns", () => {
    const previous: TranscriptSnapshotPayload = {
      sessionId: 1,
      revision: 4,
      turns: [
        { id: 1, speaker: "Others", text: "Old meeting.", start: 1.0, end: 2.0 },
      ],
      othersLive: "Old meeting.",
      youLive: "Bye.",
      othersPartial: "",
      youPartial: "",
    };

    const result = applyTranscriptUpdate(
      previous,
      makeUpdate({ sessionId: 2, revision: 0 })
    );

    expect(result.needsSnapshot).toBe(false);
    expect(result.state).toEqual({
      sessionId: 2,
      revision: 0,
      turns: [],
      othersLive: "",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    });
  });

  it("inserts added turns in chronological order (start, end, id), including late-arriving earlier turns", () => {
    let state = applyTranscriptUpdate(
      EMPTY_TRANSCRIPT,
      makeUpdate({ sessionId: 1, revision: 0 })
    ).state;

    // First turn at t=5.0s
    let res = applyTranscriptUpdate(
      state,
      makeUpdate({
        sessionId: 1,
        revision: 1,
        addedTurns: [
          { id: 1, speaker: "Others", text: "Second.", start: 5.0, end: 6.0 },
        ],
        othersLive: "Second.",
      })
    );
    expect(res.needsSnapshot).toBe(false);
    state = res.state;

    // Late-arriving turn at t=2.0s from You
    res = applyTranscriptUpdate(
      state,
      makeUpdate({
        sessionId: 1,
        revision: 2,
        addedTurns: [
          { id: 2, speaker: "You", text: "First.", start: 2.0, end: 3.0 },
        ],
        othersLive: "Second.",
        youLive: "First.",
      })
    );
    expect(res.needsSnapshot).toBe(false);
    state = res.state;

    // Tie-break by end, then id
    res = applyTranscriptUpdate(
      state,
      makeUpdate({
        sessionId: 1,
        revision: 3,
        addedTurns: [
          { id: 4, speaker: "Others", text: "Tie B.", start: 5.0, end: 6.0 },
          { id: 3, speaker: "You", text: "Tie A.", start: 5.0, end: 5.5 },
        ],
        othersLive: "Tie B.",
        youLive: "Tie A.",
      })
    );
    expect(res.needsSnapshot).toBe(false);
    expect(res.state.turns.map((t) => t.id)).toEqual([2, 3, 1, 4]);
  });

  it("removes listed turn IDs and adds replacement turns without duplicates or leftovers on Stop reformat", () => {
    const beforeStop: TranscriptSnapshotPayload = {
      sessionId: 1,
      revision: 3,
      turns: [
        { id: 1, speaker: "Others", text: "hello", start: 1.0, end: 2.0 },
        { id: 2, speaker: "You", text: "yes", start: 3.0, end: 4.0 },
        { id: 3, speaker: "Others", text: "thanks", start: 5.0, end: 6.0 },
      ],
      othersLive: "thanks",
      youLive: "yes",
      othersPartial: "",
      youPartial: "",
    };

    const res = applyTranscriptUpdate(
      beforeStop,
      makeUpdate({
        sessionId: 1,
        revision: 4,
        removedTurnIds: [1, 3],
        addedTurns: [
          { id: 4, speaker: "Others", text: "Hello.", start: 1.0, end: 2.0 },
          { id: 5, speaker: "Others", text: "Thanks.", start: 5.0, end: 6.0 },
        ],
        othersLive: "Thanks.",
        youLive: "yes",
      })
    );

    expect(res.needsSnapshot).toBe(false);
    expect(res.state.turns.map((t) => [t.id, t.text])).toEqual([
      [4, "Hello."],
      [2, "yes"],
      [5, "Thanks."],
    ]);
  });

  it("preserves the turns array reference on partial-only updates", () => {
    const initial: TranscriptSnapshotPayload = {
      sessionId: 1,
      revision: 1,
      turns: [
        { id: 1, speaker: "Others", text: "Committed.", start: 1.0, end: 2.0 },
      ],
      othersLive: "Committed.",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    };

    const res = applyTranscriptUpdate(
      initial,
      makeUpdate({
        sessionId: 1,
        revision: 2,
        othersLive: "Speaking now",
        othersPartial: "Speaking now",
      })
    );

    expect(res.needsSnapshot).toBe(false);
    expect(res.state.turns).toBe(initial.turns);
    expect(res.state.othersPartial).toBe("Speaking now");
    expect(res.state.othersLive).toBe("Speaking now");
  });

  it("ignores already-applied revisions and stale events from older Sessions", () => {
    const current: TranscriptSnapshotPayload = {
      sessionId: 2,
      revision: 5,
      turns: [
        { id: 1, speaker: "Others", text: "Current.", start: 1.0, end: 2.0 },
      ],
      othersLive: "Current.",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    };

    // Duplicate revision in same Session
    const dup = applyTranscriptUpdate(
      current,
      makeUpdate({ sessionId: 2, revision: 5, othersLive: "Stale" })
    );
    expect(dup.needsSnapshot).toBe(false);
    expect(dup.state).toBe(current);

    // Older revision in same Session
    const olderRev = applyTranscriptUpdate(
      current,
      makeUpdate({ sessionId: 2, revision: 3, othersLive: "Older" })
    );
    expect(olderRev.needsSnapshot).toBe(false);
    expect(olderRev.state).toBe(current);

    // Stale event from previous Session
    const olderSession = applyTranscriptUpdate(
      current,
      makeUpdate({ sessionId: 1, revision: 9, othersLive: "Old session" })
    );
    expect(olderSession.needsSnapshot).toBe(false);
    expect(olderSession.state).toBe(current);
  });

  it("requests a snapshot on a revision gap or unknown Session", () => {
    const current: TranscriptSnapshotPayload = {
      sessionId: 1,
      revision: 2,
      turns: [],
      othersLive: "",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    };

    // Revision gap (expected 3, got 5)
    const gap = applyTranscriptUpdate(
      current,
      makeUpdate({ sessionId: 1, revision: 5, othersLive: "Jumped ahead" })
    );
    expect(gap.needsSnapshot).toBe(true);
    expect(gap.state).toBe(current);

    // Unknown Session (jumped to session 2 rev 3 without seeing rev 0)
    const unknownSession = applyTranscriptUpdate(
      current,
      makeUpdate({ sessionId: 2, revision: 3, othersLive: "Missed start" })
    );
    expect(unknownSession.needsSnapshot).toBe(true);
    expect(unknownSession.state).toBe(current);
  });

  it("applies snapshots in sorted order and ignores stale snapshots", () => {
    const snapshot: TranscriptSnapshotPayload = {
      sessionId: 2,
      revision: 4,
      turns: [
        { id: 2, speaker: "You", text: "Later.", start: 4.0, end: 5.0 },
        { id: 1, speaker: "Others", text: "Earlier.", start: 1.0, end: 2.0 },
      ],
      othersLive: "Earlier.",
      youLive: "Later.",
      othersPartial: "",
      youPartial: "",
    };

    const applied = applyTranscriptSnapshot(EMPTY_TRANSCRIPT, snapshot);
    expect(applied.sessionId).toBe(2);
    expect(applied.revision).toBe(4);
    expect(applied.turns.map((t) => t.id)).toEqual([1, 2]);

    // Stale snapshot from same Session with lower revision is ignored
    const staleRev = applyTranscriptSnapshot(applied, {
      ...snapshot,
      revision: 3,
      othersLive: "Old",
    });
    expect(staleRev).toBe(applied);

    // Stale snapshot from older Session is ignored
    const staleSession = applyTranscriptSnapshot(applied, {
      ...snapshot,
      sessionId: 1,
      revision: 99,
    });
    expect(staleSession).toBe(applied);
  });
});
