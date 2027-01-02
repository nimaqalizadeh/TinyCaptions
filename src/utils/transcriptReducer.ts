import type {
  TranscriptSnapshotPayload,
  TranscriptTurn,
  TranscriptUpdatePayload,
} from "../bridge/types";
import { compareTurns, sortTurns } from "./formatTranscript";

export type TranscriptState = TranscriptSnapshotPayload;

export interface TranscriptUpdateResult {
  state: TranscriptState;
  needsSnapshot: boolean;
}

function insertTurnsSorted(
  existing: TranscriptTurn[],
  added: TranscriptTurn[]
): TranscriptTurn[] {
  if (added.length === 0) {
    return existing;
  }
  const next = existing.slice();
  for (const turn of added) {
    if (next.length === 0 || compareTurns(next[next.length - 1], turn) <= 0) {
      next.push(turn);
    } else {
      let lo = 0;
      let hi = next.length;
      while (lo < hi) {
        const mid = (lo + hi) >>> 1;
        if (compareTurns(next[mid], turn) <= 0) {
          lo = mid + 1;
        } else {
          hi = mid;
        }
      }
      next.splice(lo, 0, turn);
    }
  }
  return next;
}

export function applyTranscriptSnapshot(
  state: TranscriptState,
  snapshot: TranscriptSnapshotPayload
): TranscriptState {
  if (snapshot.sessionId < state.sessionId) {
    return state;
  }
  if (
    snapshot.sessionId === state.sessionId &&
    snapshot.revision < state.revision
  ) {
    return state;
  }
  return {
    sessionId: snapshot.sessionId,
    revision: snapshot.revision,
    turns: sortTurns(snapshot.turns),
    othersLive: snapshot.othersLive,
    youLive: snapshot.youLive,
    othersPartial: snapshot.othersPartial,
    youPartial: snapshot.youPartial,
  };
}

export function applyTranscriptUpdate(
  state: TranscriptState,
  update: TranscriptUpdatePayload
): TranscriptUpdateResult {
  // Stale event from an older Session
  if (update.sessionId < state.sessionId) {
    return { state, needsSnapshot: false };
  }

  // New Session
  if (update.sessionId > state.sessionId) {
    if (update.revision === 0) {
      return {
        state: {
          sessionId: update.sessionId,
          revision: 0,
          turns: sortTurns(update.addedTurns),
          othersLive: update.othersLive,
          youLive: update.youLive,
          othersPartial: update.othersPartial,
          youPartial: update.youPartial,
        },
        needsSnapshot: false,
      };
    }
    return { state, needsSnapshot: true };
  }

  // Same Session: ignore already-applied revision
  if (update.revision <= state.revision) {
    return { state, needsSnapshot: false };
  }

  // Same Session: revision gap
  if (update.revision > state.revision + 1) {
    return { state, needsSnapshot: true };
  }

  // Same Session: next sequential revision
  let nextTurns = state.turns;
  if (update.removedTurnIds.length > 0) {
    const removed = new Set(update.removedTurnIds);
    nextTurns = nextTurns.filter((turn) => !removed.has(turn.id));
  }
  if (update.addedTurns.length > 0) {
    nextTurns = insertTurnsSorted(nextTurns, update.addedTurns);
  }

  return {
    state: {
      sessionId: update.sessionId,
      revision: update.revision,
      turns: nextTurns,
      othersLive: update.othersLive,
      youLive: update.youLive,
      othersPartial: update.othersPartial,
      youPartial: update.youPartial,
    },
    needsSnapshot: false,
  };
}
