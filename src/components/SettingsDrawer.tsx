import { useState } from "react";
import type { AppSettings, AudioSourceInfo } from "../bridge/types";

export const MAX_CONTEXT_WORDS = 64;

export function parseContextWords(raw: string): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const part of raw.split(/[,\r\n]+/)) {
    const trimmed = part.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    result.push(trimmed);
    if (result.length >= MAX_CONTEXT_WORDS) break;
  }
  return result;
}

export interface SettingsDrawerProps {
  settings: AppSettings;
  audioSources: AudioSourceInfo[];
  refreshingSources: boolean;
  onRefreshSources: () => void;
  onUpdateSettings: (next: AppSettings) => void;
  onToggleScreenShareProtection: (enabled: boolean) => void;
  onClose: () => void;
}

export function SettingsDrawer({
  settings,
  audioSources,
  refreshingSources,
  onRefreshSources,
  onUpdateSettings,
  onToggleScreenShareProtection,
  onClose,
}: SettingsDrawerProps) {
  const [contextText, setContextText] = useState(() =>
    settings.contextWords.join(", ")
  );

  const hasSelectedRemote = audioSources.some(
    (s) => s.name === settings.remoteSource
  );
  const hasSelectedLocal =
    !settings.localSource ||
    audioSources.some((s) => s.name === settings.localSource);

  function handleContextWordsChange(raw: string) {
    setContextText(raw);
    onUpdateSettings({
      ...settings,
      contextWords: parseContextWords(raw),
    });
  }

  return (
    <section
      aria-label="Settings"
      className="settings-drawer"
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div className="settings-header">
        <h2 className="settings-title">Settings</h2>
        <button
          type="button"
          className="overlay-button"
          onClick={onClose}
          aria-label="Close Settings"
        >
          Close
        </button>
      </div>

      <div className="settings-field">
        <label htmlFor="remote-source-select" className="settings-label">
          Remote Source
        </label>
        <div className="settings-row">
          <select
            id="remote-source-select"
            aria-label="Remote Source"
            className="settings-select"
            value={settings.remoteSource}
            onChange={(e) =>
              onUpdateSettings({
                ...settings,
                remoteSource: e.target.value,
              })
            }
          >
            {!hasSelectedRemote && settings.remoteSource ? (
              <option value={settings.remoteSource}>
                {settings.remoteSource} (unavailable)
              </option>
            ) : null}
            {audioSources.map((source) => (
              <option key={source.name} value={source.name}>
                {source.name}
                {source.isDefault ? " (Default)" : ""}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="overlay-button"
            onClick={onRefreshSources}
            disabled={refreshingSources}
          >
            Refresh
          </button>
        </div>
      </div>

      <div className="settings-field">
        <label className="settings-checkbox-row">
          <input
            type="checkbox"
            aria-label="Enable Local Source"
            checked={settings.localSourceEnabled}
            onChange={(e) =>
              onUpdateSettings({
                ...settings,
                localSourceEnabled: e.target.checked,
              })
            }
          />
          <span className="settings-label">Enable Local Source (You)</span>
        </label>
        <label htmlFor="local-source-select" className="settings-label">
          Local Source
        </label>
        <select
          id="local-source-select"
          aria-label="Local Source"
          className="settings-select"
          disabled={!settings.localSourceEnabled}
          value={settings.localSource ?? ""}
          onChange={(e) =>
            onUpdateSettings({
              ...settings,
              localSource: e.target.value ? e.target.value : null,
            })
          }
        >
          <option value="">System Default (non-loopback)</option>
          {!hasSelectedLocal && settings.localSource ? (
            <option value={settings.localSource}>
              {settings.localSource} (unavailable)
            </option>
          ) : null}
          {audioSources.map((source) => (
            <option key={source.name} value={source.name}>
              {source.name}
              {source.isDefault ? " (Default)" : ""}
            </option>
          ))}
        </select>
        <label className="settings-checkbox-row">
          <input
            type="checkbox"
            aria-label="Show You in Compact Bar"
            checked={settings.showYouInCompactBar}
            onChange={(e) =>
              onUpdateSettings({
                ...settings,
                showYouInCompactBar: e.target.checked,
              })
            }
          />
          <span className="settings-label">Show You in Compact Bar</span>
        </label>
      </div>

      <div className="settings-field">
        <label htmlFor="context-words-input" className="settings-label">
          Context Words
        </label>
        <textarea
          id="context-words-input"
          aria-label="Context Words"
          className="settings-textarea"
          rows={2}
          placeholder="Comma- or newline-separated names, acronyms, domain terms"
          value={contextText}
          onChange={(e) => handleContextWordsChange(e.target.value)}
        />
      </div>

      <div className="settings-grid">
        <div className="settings-field">
          <div className="settings-label-row">
            <label htmlFor="font-size-input" className="settings-label">
              Font Size
            </label>
            <span className="settings-value">{settings.fontSize}px</span>
          </div>
          <input
            id="font-size-input"
            aria-label="Font Size"
            type="range"
            className="settings-range"
            min={12}
            max={36}
            step={1}
            value={settings.fontSize}
            onChange={(e) =>
              onUpdateSettings({
                ...settings,
                fontSize: Number(e.target.value),
              })
            }
          />
        </div>

        <div className="settings-field">
          <div className="settings-label-row">
            <label htmlFor="opacity-input" className="settings-label">
              Background Opacity
            </label>
            <span className="settings-value">
              {Math.round(settings.backgroundOpacity * 100)}%
            </span>
          </div>
          <input
            id="opacity-input"
            aria-label="Background Opacity"
            type="range"
            className="settings-range"
            min={0.2}
            max={1}
            step={0.02}
            value={settings.backgroundOpacity}
            onChange={(e) =>
              onUpdateSettings({
                ...settings,
                backgroundOpacity: Number(e.target.value),
              })
            }
          />
        </div>
      </div>

      <div className="settings-field">
        <label htmlFor="archive-dir-input" className="settings-label">
          Session Archive Folder
        </label>
        <input
          id="archive-dir-input"
          aria-label="Session Archive Folder"
          type="text"
          className="settings-input"
          placeholder="~/Documents/TinyCaptions"
          value={settings.archiveDir}
          onChange={(e) =>
            onUpdateSettings({
              ...settings,
              archiveDir: e.target.value,
            })
          }
        />
        <label className="settings-checkbox-row" htmlFor="save-audio-wav-toggle">
          <input
            id="save-audio-wav-toggle"
            type="checkbox"
            checked={settings.saveAudioWav}
            onChange={(e) =>
              onUpdateSettings({
                ...settings,
                saveAudioWav: e.target.checked,
              })
            }
          />
          <span className="settings-label">Save Audio WAV (16 kHz mono)</span>
        </label>
      </div>

      <div className="settings-field">
        <label className="settings-checkbox-row" htmlFor="screen-share-toggle">
          <input
            id="screen-share-toggle"
            type="checkbox"
            checked={settings.hideFromScreenShare}
            onChange={(e) => onToggleScreenShareProtection(e.target.checked)}
          />
          <span className="settings-label">Hide from Screen Share</span>
        </label>
      </div>
    </section>
  );
}
