import type { Speaker, TranscriptTurn } from "../bridge/types";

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

export function extractLiveTail(
  turns: TranscriptTurn[],
  speaker: Speaker,
  liveText: string
): string {
  const trimmedLive = liveText.trim();
  if (!trimmedLive) return "";

  const committed = turns
    .filter((t) => t.speaker === speaker)
    .map((t) => t.text.trim())
    .filter(Boolean)
    .join(" ");

  if (!committed) {
    return trimmedLive;
  }
  if (trimmedLive === committed) {
    return "";
  }
  if (trimmedLive.startsWith(committed)) {
    return trimmedLive.slice(committed.length).trim();
  }
  return "";
}

export function formatTranscriptForCopy(
  turns: TranscriptTurn[],
  othersLive: string,
  youLive: string,
  othersPartial?: string,
  youPartial?: string
): string {
  const sorted = sortTurns(turns);

  const paragraphs: string[] = [];
  for (const turn of sorted) {
    const text = turn.text.trim();
    if (!text) continue;
    paragraphs.push(`**[${formatTimestamp(turn.start)}] ${turn.speaker}:** ${text}`);
  }

  const othersTail =
    othersPartial !== undefined
      ? othersPartial.trim()
      : extractLiveTail(sorted, "Others", othersLive);
  if (othersTail) {
    paragraphs.push(`Others: ${othersTail}`);
  }

  const youTail =
    youPartial !== undefined
      ? youPartial.trim()
      : extractLiveTail(sorted, "You", youLive);
  if (youTail) {
    paragraphs.push(`You: ${youTail}`);
  }

  return paragraphs.join("\n\n");
}
