import { useCallback, useEffect, useRef, useState } from "react";
import type { BackendBridge } from "./bridge/BackendBridge";
import {
  DEFAULT_SETTINGS,
  EMPTY_TRANSCRIPT,
  FONT_SIZE_STEP,
  MAX_FONT_SIZE,
  MIN_FONT_SIZE,
  type AppSettings,
  type AudioLevelPayload,
  type AudioSourceInfo,
  type SessionStatusPayload,
  type ShortcutSettings,
  type TranscriptSnapshotPayload,
  type UnlistenFn,
  type ViewMode,
} from "./bridge/types";
import {
  CheckIcon,
  CompactBarIcon,
  CopyIcon,
  FolderIcon,
  HideEyeIcon,
  LockIcon,
  MiniPillIcon,
  SettingsGearIcon,
  SidebarIcon,
} from "./components/Icons";
import { SettingsDrawer } from "./components/SettingsDrawer";
import { TranscriptSidebar } from "./components/TranscriptSidebar";
import { errorMessage } from "./utils/errorMessage";
import {
  formatTranscriptForCopy,
  hasTranscriptContent,
} from "./utils/formatTranscript";
import {
  applyTranscriptSnapshot,
  applyTranscriptUpdate,
} from "./utils/transcriptReducer";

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
  const [transcript, setTranscript] =
    useState<TranscriptSnapshotPayload>(EMPTY_TRANSCRIPT);
  const transcriptRef = useRef<TranscriptSnapshotPayload>(EMPTY_TRANSCRIPT);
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
          setSettings(nextSettings);
          if (nextSettings.viewMode === "miniPill") {
            setSettingsOpen(false);
          }
        }
      })
    );

    let snapshotInFlight = false;
    let snapshotNeedsResync = false;
    const requestTranscriptSnapshot = () => {
      if (snapshotInFlight) {
        snapshotNeedsResync = true;
        return;
      }
      snapshotInFlight = true;
      snapshotNeedsResync = false;
      void bridge
        .getTranscriptSnapshot()
        .then((snapshot) => {
          if (!active) return;
          const next = applyTranscriptSnapshot(transcriptRef.current, snapshot);
          transcriptRef.current = next;
          setTranscript(next);
        })
        .catch(() => {
          // Ignore transient IPC error; a subsequent gap update will retry.
        })
        .finally(() => {
          snapshotInFlight = false;
          if (active && snapshotNeedsResync) {
            snapshotNeedsResync = false;
            requestTranscriptSnapshot();
          }
        });
    };

    void bridge
      .onTranscriptUpdate((update) => {
        if (!active) return;
        const result = applyTranscriptUpdate(transcriptRef.current, update);
        transcriptRef.current = result.state;
        setTranscript(result.state);
        if (result.needsSnapshot) {
          requestTranscriptSnapshot();
        }
      })
      .then((unlisten) => {
        if (active) {
          unlisteners.push(unlisten);
          requestTranscriptSnapshot();
        } else {
          unlisten();
        }
      });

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
          setStatus((prev) => ({ ...prev, error: errorMessage(err) }));
        }
      });
  }

  async function handleUpdateShortcuts(shortcuts: ShortcutSettings) {
    const saved = await bridge.updateShortcuts(shortcuts);
    setSettings(saved);
  }

  async function handleSwitchViewMode(nextMode: ViewMode) {
    if (nextMode === "miniPill") {
      setSettingsOpen(false);
    }
    setSettings((prev) => ({ ...prev, viewMode: nextMode }));
    const saved = await bridge.setViewMode(nextMode);
    setSettings(saved);
  }

  async function handleExpandFromMiniPill() {
    setSettings(await bridge.toggleMiniPill());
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
        const next = await bridge.startSession();
        setStatus(next);
      }
    } catch (err) {
      setStatus({
        state: "error",
        remoteSource: status.remoteSource,
        localSource: status.localSource,
        error: errorMessage(err),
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

  const { othersLive, youLive, othersPartial, youPartial, turns } = transcript;
  const hasYouChannel = settings.localSourceEnabled || youLive.length > 0;
  const showYouSlot = hasYouChannel && settings.showYouInCompactBar;
  const hasTranscript = hasTranscriptContent(transcript);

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
    const formattedTranscript = formatTranscriptForCopy(transcriptRef.current);
    if (!formattedTranscript) return;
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
      setStatus((prev) => ({ ...prev, error: errorMessage(err) }));
    }
  }

  const savedArchiveLabel = status.lastArchive?.directory
    ? status.lastArchive.directory.split(/[\\/]/).filter(Boolean).pop() ??
      status.lastArchive.directory
    : null;

  async function handleOpenArchiveDir(targetPath?: string) {
    try {
      await bridge.openArchiveDir(
        targetPath ?? status.lastArchive?.directory ?? settings.archiveDir
      );
    } catch (err) {
      setStatus((prev) => ({ ...prev, error: errorMessage(err) }));
    }
  }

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

  const overlayProps = {
    "aria-label": "Caption Overlay",
    "data-view-mode": settings.viewMode,
    "data-locked": String(clickThrough),
    "data-overlay-visible": String(overlayVisible),
    "data-transparent": String(settings.backgroundOpacity < 0.05),
    style: {
      backgroundColor: `rgba(15, 18, 24, ${settings.backgroundOpacity})`,
    },
  };

  if (settings.viewMode === "miniPill") {
    return (
      <section
        className="caption-overlay mini-pill"
        {...overlayProps}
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
      className={`caption-overlay ${
        settings.viewMode === "transcriptSidebar"
          ? "transcript-sidebar"
          : "compact-bar"
      }${settingsOpen ? " controls-pinned" : ""}${
        clickThrough ? " is-locked" : ""
      }`}
      {...overlayProps}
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
          ) : null}
          {savedArchiveLabel && status.lastArchive ? (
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
              className={`overlay-button icon-button${
                settings.viewMode === "compactBar" ? " is-active" : ""
              }`}
              aria-label="Compact Bar"
              title="Compact Bar"
              aria-pressed={settings.viewMode === "compactBar"}
              onClick={() => void handleSwitchViewMode("compactBar")}
            >
              <CompactBarIcon />
            </button>
            <button
              type="button"
              className={`overlay-button icon-button${
                settings.viewMode === "transcriptSidebar" ? " is-active" : ""
              }`}
              aria-label="Transcript Sidebar"
              title="Transcript Sidebar"
              aria-pressed={settings.viewMode === "transcriptSidebar"}
              onClick={() => void handleSwitchViewMode("transcriptSidebar")}
            >
              <SidebarIcon />
            </button>
            <button
              type="button"
              className="overlay-button icon-button"
              aria-label="Mini Pill"
              title="Mini Pill"
              onClick={() => void handleSwitchViewMode("miniPill")}
            >
              <MiniPillIcon />
            </button>
          </div>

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
              className="overlay-button font-size-button"
              aria-label="Decrease font size"
              title={`Decrease font size (${settings.fontSize}px)`}
              disabled={settings.fontSize <= MIN_FONT_SIZE}
              onClick={() => handleAdjustFontSize(-FONT_SIZE_STEP)}
            >
              A-
            </button>
            <button
              type="button"
              className="overlay-button font-size-button"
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
            className="overlay-button icon-button"
            aria-label="Open Archive Folder"
            title="Open Session Archive Folder"
            onClick={() => void handleOpenArchiveDir()}
          >
            <FolderIcon />
          </button>
          <button
            type="button"
            className={`overlay-button icon-button${copied ? " is-active" : ""}`}
            aria-label={copied ? "Copied!" : "Copy Transcript"}
            title={copied ? "Copied!" : "Copy Transcript"}
            onClick={() => void handleCopyTranscript()}
            disabled={!hasTranscript}
          >
            {copied ? <CheckIcon /> : <CopyIcon />}
          </button>
          <button
            type="button"
            className={`overlay-button icon-button${clickThrough ? " is-active" : ""}`}
            aria-label={clickThrough ? "Unlock" : "Lock"}
            title={clickThrough ? "Unlock Click-Through" : "Lock (Click-Through)"}
            aria-pressed={clickThrough}
            onClick={() => void handleToggleClickThrough()}
          >
            <LockIcon locked={clickThrough} />
          </button>
          <button
            type="button"
            className={`overlay-button icon-button${settingsOpen ? " is-active" : ""}`}
            aria-label="Settings"
            title="Settings"
            aria-expanded={settingsOpen}
            onClick={() => void handleToggleSettings()}
          >
            <SettingsGearIcon />
          </button>
          <button
            type="button"
            className="overlay-button icon-button"
            aria-label="Hide"
            title="Hide Overlay"
            onClick={() => void bridge.setOverlayVisible(false)}
          >
            <HideEyeIcon />
          </button>
          <button
            type="button"
            className={`session-button${isListening ? " is-listening" : ""}`}
            aria-label={isListening ? "Stop Session" : "Start Session"}
            title={isListening ? "Stop Session" : "Start Session"}
            onClick={() => void handleToggleSession()}
            disabled={busy || isFinalizing}
          >
            {isListening ? (
              <svg
                width="10"
                height="10"
                viewBox="0 0 10 10"
                aria-hidden="true"
                data-icon="stop"
              >
                <rect x="1" y="1" width="8" height="8" rx="1.5" fill="#f8fafc" />
              </svg>
            ) : (
              <svg
                width="10"
                height="10"
                viewBox="0 0 10 10"
                aria-hidden="true"
                data-icon="record"
              >
                <circle cx="5" cy="5" r="4.5" fill="#ef4444" />
              </svg>
            )}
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
          onOpenArchiveDir={() => void handleOpenArchiveDir(settings.archiveDir)}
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
