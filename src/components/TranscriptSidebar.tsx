import { useEffect, useRef } from "react";
import type { TranscriptTurn } from "../bridge/types";

export interface TranscriptSidebarProps {
  turns: TranscriptTurn[];
  othersLive: string;
  youLive: string;
  isListening: boolean;
  fontSize: number;
}

function formatTimestamp(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function TranscriptSidebar({
  turns,
  othersLive,
  youLive,
  isListening,
  fontSize,
}: TranscriptSidebarProps) {
  const logRef = useRef<HTMLDivElement | null>(null);

  const sortedTurns = [...turns].sort((a, b) =>
    a.start !== b.start ? a.start - b.start : a.id - b.id
  );

  useEffect(() => {
    const el = logRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, [sortedTurns.length, othersLive, youLive]);

  const hasContent =
    sortedTurns.length > 0 || Boolean(othersLive) || Boolean(youLive);

  return (
    <div
      ref={logRef}
      role="log"
      aria-label="Transcript history"
      aria-live="polite"
      className="transcript-sidebar-history"
    >
      {!hasContent ? (
        <p className="sidebar-empty" style={{ fontSize: `${fontSize}px` }}>
          {isListening ? "Waiting for speech…" : "No transcript yet"}
        </p>
      ) : null}

      {sortedTurns.map((turn) => (
        <article
          key={turn.id}
          data-turn-id={turn.id}
          className="transcript-turn"
          data-speaker={turn.speaker}
        >
          <div className="turn-meta">
            <span className="speaker-label" data-speaker={turn.speaker}>
              {turn.speaker}
            </span>
            <span className="turn-timestamp">{formatTimestamp(turn.start)}</span>
          </div>
          <p className="caption-text sidebar-turn-text" style={{ fontSize: `${fontSize}px` }}>
            {turn.text}
          </p>
        </article>
      ))}

      {othersLive ? (
        <article className="transcript-turn" data-speaker="Others">
          <div className="turn-meta">
            <span className="speaker-label" data-speaker="Others">
              Others
            </span>
          </div>
          <p className="caption-text sidebar-turn-text" style={{ fontSize: `${fontSize}px` }}>
            {othersLive}
          </p>
        </article>
      ) : null}

      {youLive ? (
        <article className="transcript-turn" data-speaker="You">
          <div className="turn-meta">
            <span className="speaker-label" data-speaker="You">
              You
            </span>
          </div>
          <p className="caption-text sidebar-turn-text" style={{ fontSize: `${fontSize}px` }}>
            {youLive}
          </p>
        </article>
      ) : null}
    </div>
  );
}
