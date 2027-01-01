import type { TranscriptTurn, TranscriptUpdatePayload } from "../bridge/types";

export function formatTimestamp(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function sortTurns(turns: TranscriptTurn[]): TranscriptTurn[] {
  return [...turns].sort((a, b) => {
    if (a.start !== b.start) return a.start - b.start;
    if (a.end !== b.end) return a.end - b.end;
    return a.id - b.id;
  });
}

export function formatTranscriptForCopy(
  transcript: TranscriptUpdatePayload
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
