import { useEffect, useRef } from "react";
import type { TranscriptTurn } from "../bridge/types";
import { formatTimestamp } from "../utils/formatTranscript";

export interface TranscriptSidebarProps {
  turns: TranscriptTurn[];
  othersPartial: string;
  youPartial: string;
  isListening: boolean;
  fontSize: number;
}

export function TranscriptSidebar({
  turns,
  othersPartial,
  youPartial,
  isListening,
  fontSize,
}: TranscriptSidebarProps) {
  const logRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = logRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, [turns.length, othersPartial, youPartial]);

  const hasContent =
    turns.length > 0 || Boolean(othersPartial) || Boolean(youPartial);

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

      {turns.map((turn) => (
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

      {othersPartial ? (
        <article className="transcript-turn" data-speaker="Others">
          <div className="turn-meta">
            <span className="speaker-label" data-speaker="Others">
              Others
            </span>
          </div>
          <p className="caption-text sidebar-turn-text" style={{ fontSize: `${fontSize}px` }}>
            {othersPartial}
          </p>
        </article>
      ) : null}

      {youPartial ? (
        <article className="transcript-turn" data-speaker="You">
          <div className="turn-meta">
            <span className="speaker-label" data-speaker="You">
              You
            </span>
          </div>
          <p className="caption-text sidebar-turn-text" style={{ fontSize: `${fontSize}px` }}>
            {youPartial}
          </p>
        </article>
      ) : null}
    </div>
  );
}
