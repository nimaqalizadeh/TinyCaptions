import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppSettings,
  AudioLevelPayload,
  AudioSourceInfo,
  SessionStatusPayload,
  ShortcutSettings,
  TranscriptSnapshotPayload,
  TranscriptUpdatePayload,
  UnlistenFn,
  ViewMode,
} from "./types";

export const EVENT_TRANSCRIPT_UPDATE = "transcript-update";
export const EVENT_SESSION_STATUS = "session-status";
export const EVENT_AUDIO_LEVEL = "audio-level";
export const EVENT_CLICK_THROUGH_CHANGED = "click-through-changed";
export const EVENT_SETTINGS_CHANGED = "settings-changed";
export const EVENT_OVERLAY_VISIBILITY_CHANGED = "overlay-visibility-changed";
export const EVENT_OPEN_SETTINGS_REQUESTED = "open-settings-requested";

export interface BackendBridge {
  listAudioSources(): Promise<AudioSourceInfo[]>;
  getSettings(): Promise<AppSettings>;
  updateSettings(settings: AppSettings): Promise<AppSettings>;
  updateShortcuts(shortcuts: ShortcutSettings): Promise<AppSettings>;
  onSettingsChanged(
    handler: (settings: AppSettings) => void
  ): Promise<UnlistenFn>;
  setViewMode(viewMode: ViewMode): Promise<AppSettings>;
  toggleMiniPill(): Promise<AppSettings>;
  setClickThrough(locked: boolean): Promise<boolean>;
  onClickThroughChanged(
    handler: (locked: boolean) => void
  ): Promise<UnlistenFn>;
  setOverlayVisible(visible: boolean): Promise<boolean>;
  onOverlayVisibilityChanged(
    handler: (visible: boolean) => void
  ): Promise<UnlistenFn>;
  onOpenSettingsRequested(handler: () => void): Promise<UnlistenFn>;
  setContentProtected(enabled: boolean): Promise<AppSettings>;
  getSessionStatus(): Promise<SessionStatusPayload>;
  getTranscriptSnapshot(): Promise<TranscriptSnapshotPayload>;
  startSession(): Promise<SessionStatusPayload>;
  stopSession(): Promise<SessionStatusPayload>;
  onTranscriptUpdate(
    handler: (payload: TranscriptUpdatePayload) => void
  ): Promise<UnlistenFn>;
  onSessionStatus(
    handler: (payload: SessionStatusPayload) => void
  ): Promise<UnlistenFn>;
  onAudioLevel(
    handler: (payload: AudioLevelPayload) => void
  ): Promise<UnlistenFn>;
  copyToClipboard(text: string): Promise<void>;
  openArchiveDir(path?: string): Promise<void>;
  startDragging(): Promise<void>;
}

export class TauriBackendBridge implements BackendBridge {
  async listAudioSources(): Promise<AudioSourceInfo[]> {
    return invoke<AudioSourceInfo[]>("list_audio_sources");
  }

  async getSettings(): Promise<AppSettings> {
    return invoke<AppSettings>("get_settings");
  }

  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    return invoke<AppSettings>("update_settings", { settings });
  }

  async updateShortcuts(shortcuts: ShortcutSettings): Promise<AppSettings> {
    return invoke<AppSettings>("update_shortcuts", { shortcuts });
  }

  async onSettingsChanged(
    handler: (settings: AppSettings) => void
  ): Promise<UnlistenFn> {
    return listen<AppSettings>(EVENT_SETTINGS_CHANGED, (event) => {
      handler(event.payload);
    });
  }

  async setViewMode(viewMode: ViewMode): Promise<AppSettings> {
    return invoke<AppSettings>("set_view_mode", { viewMode });
  }

  async toggleMiniPill(): Promise<AppSettings> {
    return invoke<AppSettings>("toggle_mini_pill");
  }

  async setClickThrough(locked: boolean): Promise<boolean> {
    return invoke<boolean>("set_click_through", { locked });
  }

  async onClickThroughChanged(
    handler: (locked: boolean) => void
  ): Promise<UnlistenFn> {
    return listen<boolean>(EVENT_CLICK_THROUGH_CHANGED, (event) => {
      handler(event.payload);
    });
  }

  async setOverlayVisible(visible: boolean): Promise<boolean> {
    return invoke<boolean>("set_overlay_visible", { visible });
  }

  async onOverlayVisibilityChanged(
    handler: (visible: boolean) => void
  ): Promise<UnlistenFn> {
    return listen<boolean>(EVENT_OVERLAY_VISIBILITY_CHANGED, (event) => {
      handler(event.payload);
    });
  }

  async onOpenSettingsRequested(handler: () => void): Promise<UnlistenFn> {
    return listen(EVENT_OPEN_SETTINGS_REQUESTED, () => {
      handler();
    });
  }

  async setContentProtected(enabled: boolean): Promise<AppSettings> {
    return invoke<AppSettings>("set_content_protected", { enabled });
  }

  async getSessionStatus(): Promise<SessionStatusPayload> {
    return invoke<SessionStatusPayload>("get_session_status");
  }

  async getTranscriptSnapshot(): Promise<TranscriptSnapshotPayload> {
    return invoke<TranscriptSnapshotPayload>("get_transcript_snapshot");
  }

  async startSession(): Promise<SessionStatusPayload> {
    return invoke<SessionStatusPayload>("start_session");
  }

  async stopSession(): Promise<SessionStatusPayload> {
    return invoke<SessionStatusPayload>("stop_session");
  }

  async onTranscriptUpdate(
    handler: (payload: TranscriptUpdatePayload) => void
  ): Promise<UnlistenFn> {
    return listen<TranscriptUpdatePayload>(EVENT_TRANSCRIPT_UPDATE, (event) => {
      handler(event.payload);
    });
  }

  async onSessionStatus(
    handler: (payload: SessionStatusPayload) => void
  ): Promise<UnlistenFn> {
    return listen<SessionStatusPayload>(EVENT_SESSION_STATUS, (event) => {
      handler(event.payload);
    });
  }

  async onAudioLevel(
    handler: (payload: AudioLevelPayload) => void
  ): Promise<UnlistenFn> {
    return listen<AudioLevelPayload>(EVENT_AUDIO_LEVEL, (event) => {
      handler(event.payload);
    });
  }

  async copyToClipboard(text: string): Promise<void> {
    await invoke<void>("copy_to_clipboard", { text });
  }

  async openArchiveDir(path?: string): Promise<void> {
    await invoke<void>("open_archive_dir", { path: path ?? null });
  }

  async startDragging(): Promise<void> {
    await getCurrentWindow().startDragging();
  }
}
