import { useCallback, useEffect, useRef, useState } from "react";
import type { BackendBridge } from "./bridge/BackendBridge";
import {
  DEFAULT_SETTINGS,
  FONT_SIZE_STEP,
  MAX_FONT_SIZE,
  MIN_FONT_SIZE,
  type AppSettings,
  type AudioLevelPayload,
  type AudioSourceInfo,
  type SessionStatusPayload,
  type ShortcutSettings,
  type SidebarDock,
  type SnapPreset,
  type TranscriptTurn,
  type UnlistenFn,
  type ViewMode,
} from "./bridge/types";
import { SettingsDrawer } from "./components/SettingsDrawer";
import { TranscriptSidebar } from "./components/TranscriptSidebar";
import {
  extractLiveTail,
  formatTranscriptForCopy,
} from "./utils/formatTranscript";

export interface AppProps {
  bridge: BackendBridge;
}

const SNAP_PRESETS: Array<{ preset: SnapPreset; label: string; short: string }> =
  [
    { preset: "bottom", label: "Snap Bottom", short: "B" },
    { preset: "top", label: "Snap Top", short: "T" },
    { preset: "topLeft", label: "Snap Top Left", short: "TL" },
    { preset: "topRight", label: "Snap Top Right", short: "TR" },
    { preset: "bottomLeft", label: "Snap Bottom Left", short: "BL" },
    { preset: "bottomRight", label: "Snap Bottom Right", short: "BR" },
  ];

export function App({ bridge }: AppProps) {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [previousViewMode, setPreviousViewMode] =
    useState<ViewMode>("compactBar");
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
  const [othersPartial, setOthersPartial] = useState("");
  const [youPartial, setYouPartial] = useState("");
  const [turns, setTurns] = useState<TranscriptTurn[]>([]);
  const [audioLevel, setAudioLevel] = useState<AudioLevelPayload>({
    others: 0,
    you: 0,
  });
  const [clickThrough, setClickThrough] = useState(false);
  const [overlayVisible, setOverlayVisible] = useState(true);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const copiedTimerRef = useRef<number | null>(null);
  const settingsRequestIdRef = useRef(0);
  const othersTextRef = useRef<HTMLParagraphElement | null>(null);
  const youTextRef = useRef<HTMLParagraphElement | null>(null);

  const refreshAudioSources = useCallback(async () => {
    setRefreshingSources(true);
    try {
      const sources = await bridge.listAudioSources();
      setAudioSources(sources);
    } finally {
      setRefreshingSources(false);
    }
  }, [bridge]);

  useEffect(() => {
    let active = true;
    const unlisteners: UnlistenFn[] = [];

    const subscribe = (promise: Promise<UnlistenFn>) => {
      void promise.then((unlisten) => {
        if (active) {
          unlisteners.push(unlisten);
        } else {
          unlisten();
        }
      });
    };

    void bridge.getSettings().then((loaded) => {
      if (active) {
        setSettings(loaded);
        if (loaded.viewMode !== "miniPill") {
          setPreviousViewMode(loaded.viewMode);
        }
      }
    });

    void bridge.getSessionStatus().then((initialStatus) => {
      if (active) {
        setStatus(initialStatus);
      }
    });

    subscribe(
      bridge.onSettingsChanged((nextSettings) => {
        if (active) {
          setSettings((prev) => {
            if (
              nextSettings.viewMode === "miniPill" &&
              prev.viewMode !== "miniPill"
            ) {
              setPreviousViewMode(prev.viewMode);
              setSettingsOpen(false);
            } else if (nextSettings.viewMode !== "miniPill") {
              setPreviousViewMode(nextSettings.viewMode);
            }
            return nextSettings;
          });
        }
      })
    );

    subscribe(
      bridge.onTranscriptUpdate((update) => {
        if (active) {
          setOthersLive(update.othersLive);
          setYouLive(update.youLive);
          setOthersPartial(
            update.othersPartial ??
              extractLiveTail(update.turns, "Others", update.othersLive)
          );
          setYouPartial(
            update.youPartial ??
              extractLiveTail(update.turns, "You", update.youLive)
          );
          setTurns(update.turns);
        }
      })
    );

    subscribe(
      bridge.onSessionStatus((nextStatus) => {
        if (active) {
          setStatus(nextStatus);
          if (nextStatus.state !== "listening") {
            setAudioLevel({ others: 0, you: 0 });
          }
        }
      })
    );

    subscribe(
      bridge.onAudioLevel((level) => {
        if (active) {
          setAudioLevel(level);
        }
      })
    );

    subscribe(
      bridge.onClickThroughChanged((locked) => {
        if (active) {
          setClickThrough(locked);
        }
      })
    );

    subscribe(
      bridge.onOverlayVisibilityChanged((visible) => {
        if (active) {
          setOverlayVisible(visible);
        }
      })
    );

    subscribe(
      bridge.onOpenSettingsRequested(() => {
        if (active) {
          setSettingsOpen(true);
          void refreshAudioSources();
        }
      })
    );

    return () => {
      active = false;
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [bridge, refreshAudioSources]);

  const isListening = status.state === "listening";
  const isFinalizing = status.state === "finalizing";

  async function handleToggleSettings() {
    const nextOpen = !settingsOpen;
    setSettingsOpen(nextOpen);
    if (nextOpen) {
      await refreshAudioSources();
    }
  }

  function handleUpdateSettings(next: AppSettings) {
    setSettings(next);
    const requestId = ++settingsRequestIdRef.current;
    void bridge
      .updateSettings(next)
      .then((saved) => {
        if (requestId === settingsRequestIdRef.current) {
          setSettings(saved);
        }
      })
      .catch((err) => {
        if (requestId === settingsRequestIdRef.current) {
          const message = err instanceof Error ? err.message : String(err);
          setStatus((prev) => ({ ...prev, error: message }));
        }
      });
  }

  async function handleUpdateShortcuts(shortcuts: ShortcutSettings) {
    const saved = await bridge.updateShortcuts(shortcuts);
    setSettings(saved);
  }

  async function handleSwitchViewMode(nextMode: ViewMode) {
    if (nextMode === "miniPill" && settings.viewMode !== "miniPill") {
      setPreviousViewMode(settings.viewMode);
    } else if (nextMode !== "miniPill") {
      setPreviousViewMode(nextMode);
    }
    if (nextMode === "miniPill") {
      setSettingsOpen(false);
    }
    setSettings((prev) => ({ ...prev, viewMode: nextMode }));
    const saved = await bridge.setViewMode(nextMode);
    setSettings(saved);
  }

  async function handleExpandFromMiniPill() {
    const target =
      previousViewMode === "miniPill" ? "compactBar" : previousViewMode;
    await handleSwitchViewMode(target);
  }

  async function handleSetSidebarDock(dock: SidebarDock) {
    setSettings((prev) => ({ ...prev, sidebarDock: dock }));
    const saved = await bridge.setSidebarDock(dock);
    setSettings(saved);
  }

  async function handleSnapWindow(preset: SnapPreset) {
    setSettings((prev) => ({
      ...prev,
      snapPreset: preset,
      viewMode: "compactBar",
    }));
    const saved = await bridge.snapWindow(preset);
    setSettings(saved);
  }

  async function handleToggleClickThrough() {
    const nextLocked = !clickThrough;
    if (nextLocked) {
      setSettingsOpen(false);
    }
    setClickThrough(nextLocked);
    const applied = await bridge.setClickThrough(nextLocked);
    setClickThrough(applied);
  }

  async function handleToggleScreenShareProtection(enabled: boolean) {
    setSettings((prev) => ({ ...prev, hideFromScreenShare: enabled }));
    const saved = await bridge.setContentProtected(enabled);
    setSettings(saved);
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
        setOthersPartial("");
        setYouPartial("");
        setTurns([]);
        const next = await bridge.startSession({
          remoteSource: settings.remoteSource,
          localSourceEnabled: settings.localSourceEnabled,
          localSource: settings.localSource,
          contextWords: settings.contextWords,
        });
        setStatus(next);
      }
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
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
  const formattedTranscript = formatTranscriptForCopy(
    turns,
    othersLive,
    youLive,
    othersPartial,
    youPartial
  );
  const hasTranscript = formattedTranscript.length > 0;

  useEffect(() => {
    if (othersTextRef.current) {
      othersTextRef.current.scrollTop = othersTextRef.current.scrollHeight;
    }
  }, [othersLive]);

  useEffect(() => {
    if (youTextRef.current) {
      youTextRef.current.scrollTop = youTextRef.current.scrollHeight;
    }
  }, [youLive]);

  async function handleCopyTranscript() {
    if (!hasTranscript) return;
    try {
      await bridge.copyToClipboard(formattedTranscript);
      setCopied(true);
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
      copiedTimerRef.current = window.setTimeout(() => {
        setCopied(false);
        copiedTimerRef.current = null;
      }, 2000);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setStatus((prev) => ({ ...prev, error: message }));
    }
  }

  const savedArchiveLabel = status.lastArchive?.directory
    ? status.lastArchive.directory.split(/[\\/]/).filter(Boolean).pop() ??
      status.lastArchive.directory
    : null;

  function handleToggleShowYou() {
    handleUpdateSettings({
      ...settings,
      showYouInCompactBar: !settings.showYouInCompactBar,
    });
  }

  function handleAdjustFontSize(delta: number) {
    const nextFontSize = Math.max(
      MIN_FONT_SIZE,
      Math.min(MAX_FONT_SIZE, settings.fontSize + delta)
    );
    if (nextFontSize === settings.fontSize) return;
    handleUpdateSettings({
      ...settings,
      fontSize: nextFontSize,
    });
  }

  const statusLabel =
    status.state === "listening"
      ? "Listening"
      : status.state === "finalizing"
        ? "Finalizing"
        : status.state === "error"
          ? "Error"
          : "Idle";

  if (settings.viewMode === "miniPill") {
    return (
      <section
        aria-label="Caption Overlay"
        className="caption-overlay mini-pill"
        data-view-mode={settings.viewMode}
        data-sidebar-dock={settings.sidebarDock}
        data-locked={String(clickThrough)}
        data-overlay-visible={String(overlayVisible)}
        style={{
          backgroundColor: `rgba(15, 18, 24, ${settings.backgroundOpacity})`,
        }}
        onMouseDown={handleHeaderMouseDown}
      >
        <span className="status-badge" data-state={status.state}>
          <span className="status-dot" data-state={status.state} />
          {statusLabel}
        </span>
        <button
          type="button"
          className="overlay-button"
          onClick={() => void handleExpandFromMiniPill()}
        >
          Expand
        </button>
      </section>
    );
  }

  return (
    <section
      aria-label="Caption Overlay"
      className={`caption-overlay ${
        settings.viewMode === "transcriptSidebar"
          ? "transcript-sidebar"
          : "compact-bar"
      }${settingsOpen ? " controls-pinned" : ""}${
        clickThrough ? " is-locked" : ""
      }`}
      data-view-mode={settings.viewMode}
      data-sidebar-dock={settings.sidebarDock}
      data-locked={String(clickThrough)}
      data-overlay-visible={String(overlayVisible)}
      style={{
        backgroundColor: `rgba(15, 18, 24, ${settings.backgroundOpacity})`,
      }}
    >
      <div className="overlay-header" onMouseDown={handleHeaderMouseDown}>
        <div className="status-group">
          <span className="status-badge" data-state={status.state}>
            {statusLabel}
          </span>
          {isListening ? (
            <span
              className="audio-level-meter"
              aria-label="Audio level"
              data-others-level={audioLevel.others.toFixed(2)}
              data-you-level={audioLevel.you.toFixed(2)}
            >
              <span
                className="audio-level-bar audio-level-bar-others"
                style={{
                  transform: `scaleX(${Math.max(0.08, Math.min(1, audioLevel.others))})`,
                }}
              />
              {settings.localSourceEnabled ? (
                <span
                  className="audio-level-bar audio-level-bar-you"
                  style={{
                    transform: `scaleX(${Math.max(0.08, Math.min(1, audioLevel.you))})`,
                  }}
                />
              ) : null}
            </span>
          ) : null}
          {clickThrough ? (
            <span className="lock-banner" role="status">
              Click-through locked — unlock from menu bar
            </span>
          ) : null}
          {status.error ? (
            <span className="status-error" role="status">
              {status.error}
            </span>
          ) : savedArchiveLabel && status.lastArchive ? (
            <span
              className="status-archive"
              role="status"
              title={status.lastArchive.directory}
            >
              Saved: {savedArchiveLabel}
            </span>
          ) : null}
        </div>
        <div className="header-actions hover-toolbar">
          <div className="toolbar-group" role="group" aria-label="View Mode">
            <button
              type="button"
              className={`overlay-button${
                settings.viewMode === "compactBar" ? " is-active" : ""
              }`}
              aria-pressed={settings.viewMode === "compactBar"}
              onClick={() => void handleSwitchViewMode("compactBar")}
            >
              Compact Bar
            </button>
            <button
              type="button"
              className={`overlay-button${
                settings.viewMode === "transcriptSidebar" ? " is-active" : ""
              }`}
              aria-pressed={settings.viewMode === "transcriptSidebar"}
              onClick={() => void handleSwitchViewMode("transcriptSidebar")}
            >
              Transcript Sidebar
            </button>
            <button
              type="button"
              className="overlay-button"
              onClick={() => void handleSwitchViewMode("miniPill")}
            >
              Mini Pill
            </button>
          </div>

          {settings.viewMode === "compactBar" ? (
            <div className="toolbar-group" role="group" aria-label="Snap Presets">
              {SNAP_PRESETS.map(({ preset, label, short }) => (
                <button
                  key={preset}
                  type="button"
                  className={`overlay-button snap-button${
                    settings.snapPreset === preset ? " is-active" : ""
                  }`}
                  aria-label={label}
                  title={label}
                  aria-pressed={settings.snapPreset === preset}
                  onClick={() => void handleSnapWindow(preset)}
                >
                  {short}
                </button>
              ))}
            </div>
          ) : null}

          {settings.viewMode === "transcriptSidebar" ? (
            <div className="toolbar-group" role="group" aria-label="Sidebar Dock">
              <button
                type="button"
                className={`overlay-button${
                  settings.sidebarDock === "left" ? " is-active" : ""
                }`}
                aria-pressed={settings.sidebarDock === "left"}
                onClick={() => void handleSetSidebarDock("left")}
              >
                Dock Left
              </button>
              <button
                type="button"
                className={`overlay-button${
                  settings.sidebarDock === "right" ? " is-active" : ""
                }`}
                aria-pressed={settings.sidebarDock === "right"}
                onClick={() => void handleSetSidebarDock("right")}
              >
                Dock Right
              </button>
            </div>
          ) : null}

          {settings.viewMode === "compactBar" && hasYouChannel ? (
            <button
              type="button"
              className="overlay-button"
              aria-pressed={settings.showYouInCompactBar}
              onClick={handleToggleShowYou}
            >
              {settings.showYouInCompactBar ? "Hide You" : "Show You"}
            </button>
          ) : null}

          <div className="toolbar-group" role="group" aria-label="Text Size Controls">
            <button
              type="button"
              className="overlay-button snap-button"
              aria-label="Decrease font size"
              title={`Decrease font size (${settings.fontSize}px)`}
              disabled={settings.fontSize <= MIN_FONT_SIZE}
              onClick={() => handleAdjustFontSize(-FONT_SIZE_STEP)}
            >
              A-
            </button>
            <button
              type="button"
              className="overlay-button snap-button"
              aria-label="Increase font size"
              title={`Increase font size (${settings.fontSize}px)`}
              disabled={settings.fontSize >= MAX_FONT_SIZE}
              onClick={() => handleAdjustFontSize(FONT_SIZE_STEP)}
            >
              A+
            </button>
          </div>

          <button
            type="button"
            className={`overlay-button${copied ? " is-active" : ""}`}
            onClick={() => void handleCopyTranscript()}
            disabled={!hasTranscript}
          >
            {copied ? "Copied!" : "Copy Transcript"}
          </button>
          <button
            type="button"
            className={`overlay-button${clickThrough ? " is-active" : ""}`}
            aria-pressed={clickThrough}
            onClick={() => void handleToggleClickThrough()}
          >
            {clickThrough ? "Unlock" : "Lock"}
          </button>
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
            className="overlay-button"
            onClick={() => void bridge.setOverlayVisible(false)}
          >
            Hide
          </button>
          <button
            type="button"
            className="session-button"
            onClick={() => void handleToggleSession()}
            disabled={busy || isFinalizing}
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
          onUpdateShortcuts={handleUpdateShortcuts}
          onToggleScreenShareProtection={(enabled) =>
            void handleToggleScreenShareProtection(enabled)
          }
          onClose={() => setSettingsOpen(false)}
        />
      ) : null}

      {settings.viewMode === "transcriptSidebar" ? (
        <TranscriptSidebar
          turns={turns}
          othersPartial={othersPartial}
          youPartial={youPartial}
          isListening={isListening}
          fontSize={settings.fontSize}
        />
      ) : (
        <div className="caption-slots">
          <div
            className="caption-slot"
            aria-label="Others live captions"
            aria-live="polite"
          >
            <span className="speaker-label">Others</span>
            <p
              ref={othersTextRef}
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
                ref={youTextRef}
                className="caption-text"
                style={{ fontSize: `${settings.fontSize}px` }}
              >
                {youLive || (isListening ? "Waiting for speech…" : "Ready")}
              </p>
            </div>
          ) : null}
        </div>
      )}
    </section>
  );
}
