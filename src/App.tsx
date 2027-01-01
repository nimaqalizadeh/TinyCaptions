import { useCallback, useEffect, useState } from "react";
import type { BackendBridge } from "./bridge/BackendBridge";
import {
  DEFAULT_SETTINGS,
  type AppSettings,
  type AudioSourceInfo,
  type SessionStatusPayload,
  type UnlistenFn,
} from "./bridge/types";
import { SettingsDrawer } from "./components/SettingsDrawer";

export interface AppProps {
  bridge: BackendBridge;
}

export function App({ bridge }: AppProps) {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [audioSources, setAudioSources] = useState<AudioSourceInfo[]>([]);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [refreshingSources, setRefreshingSources] = useState(false);
  const [status, setStatus] = useState<SessionStatusPayload>({
    state: "idle",
    remoteSource: null,
    localSource: null,
    error: null,
  });
  const [othersLive, setOthersLive] = useState("");
  const [youLive, setYouLive] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    const unlisteners: UnlistenFn[] = [];

    void bridge.getSettings().then((loaded) => {
      if (active) {
        setSettings(loaded);
      }
    });

    void bridge.onTranscriptUpdate((update) => {
      if (active) {
        setOthersLive(update.othersLive);
        setYouLive(update.youLive);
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

  const refreshAudioSources = useCallback(async () => {
    setRefreshingSources(true);
    try {
      const sources = await bridge.listAudioSources();
      setAudioSources(sources);
    } finally {
      setRefreshingSources(false);
    }
  }, [bridge]);

  async function handleToggleSettings() {
    const nextOpen = !settingsOpen;
    setSettingsOpen(nextOpen);
    if (nextOpen) {
      await refreshAudioSources();
    }
  }

  function handleUpdateSettings(next: AppSettings) {
    setSettings(next);
    void bridge.updateSettings(next).then((saved) => {
      setSettings(saved);
    });
  }

  async function handleToggleSession() {
    if (busy) return;
    setBusy(true);
    try {
      if (isListening) {
        const next = await bridge.stopSession();
        setStatus(next);
      } else {
        setOthersLive("");
        setYouLive("");
        const next = await bridge.startSession({
          remoteSource: settings.remoteSource,
          localSourceEnabled: settings.localSourceEnabled,
          localSource: settings.localSource,
          contextWords: settings.contextWords,
        });
        setStatus(next);
      }
    } catch (err) {
      const message =
        err instanceof Error ? err.message : String(err);
      setStatus({
        state: "error",
        remoteSource: status.remoteSource,
        localSource: status.localSource,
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

  const hasYouChannel = settings.localSourceEnabled || youLive.length > 0;
  const showYouSlot = hasYouChannel && settings.showYouInCompactBar;

  function handleToggleShowYou() {
    handleUpdateSettings({
      ...settings,
      showYouInCompactBar: !settings.showYouInCompactBar,
    });
  }

  return (
    <section
      aria-label="Caption Overlay"
      className="caption-overlay compact-bar"
      style={{
        backgroundColor: `rgba(15, 18, 24, ${settings.backgroundOpacity})`,
      }}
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
        <div className="header-actions">
          {hasYouChannel ? (
            <button
              type="button"
              className="overlay-button"
              aria-pressed={settings.showYouInCompactBar}
              onClick={handleToggleShowYou}
            >
              {settings.showYouInCompactBar ? "Hide You" : "Show You"}
            </button>
          ) : null}
          <button
            type="button"
            className="overlay-button"
            aria-expanded={settingsOpen}
            onClick={() => void handleToggleSettings()}
          >
            Settings
          </button>
          <button
            type="button"
            className="session-button"
            onClick={() => void handleToggleSession()}
            disabled={busy}
          >
            {isListening ? "Stop Session" : "Start Session"}
          </button>
        </div>
      </div>

      {settingsOpen ? (
        <SettingsDrawer
          settings={settings}
          audioSources={audioSources}
          refreshingSources={refreshingSources}
          onRefreshSources={() => void refreshAudioSources()}
          onUpdateSettings={handleUpdateSettings}
          onClose={() => setSettingsOpen(false)}
        />
      ) : null}

      <div className="caption-slots">
        <div
          className="caption-slot"
          aria-label="Others live captions"
          aria-live="polite"
        >
          <span className="speaker-label">Others</span>
          <p
            className="caption-text"
            style={{ fontSize: `${settings.fontSize}px` }}
          >
            {othersLive || (isListening ? "Waiting for speech…" : "Ready")}
          </p>
        </div>
        {showYouSlot ? (
          <div
            className="caption-slot caption-slot-you"
            aria-label="You live captions"
            aria-live="polite"
          >
            <span className="speaker-label speaker-label-you">You</span>
            <p
              className="caption-text"
              style={{ fontSize: `${settings.fontSize}px` }}
            >
              {youLive || (isListening ? "Waiting for speech…" : "Ready")}
            </p>
          </div>
        ) : null}
      </div>
    </section>
  );
}
