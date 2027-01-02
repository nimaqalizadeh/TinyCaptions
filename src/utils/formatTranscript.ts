import type {
  TranscriptSnapshotPayload,
  TranscriptTurn,
} from "../bridge/types";

export function formatTimestamp(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function compareTurns(a: TranscriptTurn, b: TranscriptTurn): number {
  if (a.start !== b.start) return a.start - b.start;
  if (a.end !== b.end) return a.end - b.end;
  return a.id - b.id;
}

export function sortTurns(turns: TranscriptTurn[]): TranscriptTurn[] {
  return [...turns].sort(compareTurns);
}

export function hasTranscriptContent(
  transcript: TranscriptSnapshotPayload
): boolean {
  return (
    transcript.turns.length > 0 ||
    transcript.othersPartial.trim().length > 0 ||
    transcript.youPartial.trim().length > 0
  );
}

export function formatTranscriptForCopy(
  transcript: TranscriptSnapshotPayload
): string {
  const paragraphs = sortTurns(transcript.turns)
    .filter((turn) => turn.text.trim())
    .map(
      (turn) =>
        `**[${formatTimestamp(turn.start)}] ${turn.speaker}:** ${turn.text.trim()}`
    );

  const othersPartial = transcript.othersPartial.trim();
  if (othersPartial) paragraphs.push(`Others: ${othersPartial}`);
  const youPartial = transcript.youPartial.trim();
  if (youPartial) paragraphs.push(`You: ${youPartial}`);

  return paragraphs.join("\n\n");
}
