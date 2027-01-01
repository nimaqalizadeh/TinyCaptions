import type { Speaker, TranscriptTurn } from "../bridge/types";

function formatTimestamp(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

function extractLiveTail(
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
  youLive: string
): string {
  const sorted = [...turns].sort((a, b) =>
    a.start !== b.start ? a.start - b.start : a.id - b.id
  );

  const paragraphs: string[] = [];
  for (const turn of sorted) {
    const text = turn.text.trim();
    if (!text) continue;
    paragraphs.push(`**[${formatTimestamp(turn.start)}] ${turn.speaker}:** ${text}`);
  }

  const othersTail = extractLiveTail(sorted, "Others", othersLive);
  if (othersTail) {
    paragraphs.push(`Others: ${othersTail}`);
  }

  const youTail = extractLiveTail(sorted, "You", youLive);
  if (youTail) {
    paragraphs.push(`You: ${youTail}`);
  }

  return paragraphs.join("\n\n");
}
