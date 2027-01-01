import { useEffect, useState } from "react";
import type { BackendBridge } from "./bridge/BackendBridge";
import type { SessionStatusPayload, UnlistenFn } from "./bridge/types";

export interface AppProps {
  bridge: BackendBridge;
}

const DEFAULT_OPACITY = 0.86;

export function App({ bridge }: AppProps) {
  const [status, setStatus] = useState<SessionStatusPayload>({
    state: "idle",
    remoteSource: null,
    error: null,
  });
  const [othersLive, setOthersLive] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    const unlisteners: UnlistenFn[] = [];

    void bridge.onTranscriptUpdate((update) => {
      if (active) {
        setOthersLive(update.othersLive);
      }
    }).then((unlisten) => {
      if (active) {
        unlisteners.push(unlisten);
      } else {
        unlisten();
      }
    });

    void bridge.onSessionStatus((nextStatus) => {
      if (active) {
        setStatus(nextStatus);
      }
    }).then((unlisten) => {
      if (active) {
        unlisteners.push(unlisten);
      } else {
        unlisten();
      }
    });

    return () => {
      active = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [bridge]);

  const isListening = status.state === "listening";

  async function handleToggleSession() {
    if (busy) return;
    setBusy(true);
    try {
      if (isListening) {
        const next = await bridge.stopSession();
        setStatus(next);
      } else {
        setOthersLive("");
        const next = await bridge.startSession();
        setStatus(next);
      }
    } catch (err) {
      const message =
        err instanceof Error ? err.message : String(err);
      setStatus({
        state: "error",
        remoteSource: status.remoteSource,
        error: message,
      });
    } finally {
      setBusy(false);
    }
  }

  function handleHeaderMouseDown(e: React.MouseEvent<HTMLDivElement>) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest("button")) return;
    void bridge.startDragging();
  }

  return (
    <section
      aria-label="Caption Overlay"
      className="caption-overlay compact-bar"
      style={{ backgroundColor: `rgba(15, 18, 24, ${DEFAULT_OPACITY})` }}
    >
      <div className="overlay-header" onMouseDown={handleHeaderMouseDown}>
        <div className="status-group">
          <span className="status-badge" data-state={status.state}>
            {status.state === "listening"
              ? "Listening"
              : status.state === "finalizing"
                ? "Finalizing"
                : status.state === "error"
                  ? "Error"
                  : "Idle"}
          </span>
          {status.error ? (
            <span className="status-error" role="status">
              {status.error}
            </span>
          ) : null}
        </div>
        <button
          type="button"
          className="session-button"
          onClick={() => void handleToggleSession()}
          disabled={busy}
        >
          {isListening ? "Stop Session" : "Start Session"}
        </button>
      </div>

      <div className="caption-slots">
        <div
          className="caption-slot"
          aria-label="Others live captions"
          aria-live="polite"
        >
          <span className="speaker-label">Others</span>
          <p className="caption-text">
            {othersLive || (isListening ? "Waiting for speech…" : "Ready")}
          </p>
        </div>
      </div>
    </section>
  );
}
