import type { BackendBridge } from "./BackendBridge";
import {
  DEFAULT_ARCHIVE_DIR,
  DEFAULT_SETTINGS,
  EMPTY_TRANSCRIPT,
  type AppSettings,
  type AudioLevelPayload,
  type AudioSourceInfo,
  type SessionArchiveInfo,
  type SessionStatusPayload,
  type ShortcutSettings,
  type TranscriptSnapshotPayload,
  type TranscriptUpdatePayload,
  type UnlistenFn,
  type ViewMode,
} from "./types";

function cloneSettings(settings: AppSettings): AppSettings {
  return {
    ...settings,
    contextWords: [...settings.contextWords],
    viewModeBounds: {
      compactBar: settings.viewModeBounds.compactBar
        ? { ...settings.viewModeBounds.compactBar }
        : null,
      transcriptSidebar: settings.viewModeBounds.transcriptSidebar
        ? { ...settings.viewModeBounds.transcriptSidebar }
        : null,
      miniPill: settings.viewModeBounds.miniPill
        ? { ...settings.viewModeBounds.miniPill }
        : null,
    },
    shortcuts: { ...settings.shortcuts },
  };
}

export class FakeBackendBridge implements BackendBridge {
  public audioSources: AudioSourceInfo[] = [
    { name: "BlackHole 2ch", isDefault: false },
    { name: "Built-in Microphone", isDefault: true },
  ];
  public settings: AppSettings = cloneSettings(DEFAULT_SETTINGS);
  public listAudioSourcesCalls = 0;
  public openArchiveDirCalls: Array<string | undefined> = [];
  public updateSettingsCalls: AppSettings[] = [];
  public updateShortcutsCalls: ShortcutSettings[] = [];
  public setViewModeCalls: ViewMode[] = [];
  public toggleMiniPillCalls = 0;
  public setClickThroughCalls: boolean[] = [];
  public setOverlayVisibleCalls: boolean[] = [];
  public setContentProtectedCalls: boolean[] = [];
  /** The saved settings each Session started with, as the backend reads them. */
  public startCalls: AppSettings[] = [];
  public stopCalls = 0;
  public dragCalls = 0;
  public copiedTexts: string[] = [];
  public nextStopArchive: SessionArchiveInfo | null = null;
  public startError: string | null = null;
  public updateShortcutsError: string | null = null;
  public clickThrough = false;
  public overlayVisible = true;
  public getTranscriptSnapshotCalls = 0;
  public transcriptSnapshot: TranscriptSnapshotPayload = {
    ...EMPTY_TRANSCRIPT,
    turns: [],
  };

  private nextSessionId = 0;

  private status: SessionStatusPayload = {
    state: "idle",
    remoteSource: null,
    localSource: null,
    error: null,
    lastArchive: null,
  };
  private previousViewMode: ViewMode = "compactBar";
  private transcriptHandlers = new Set<
    (payload: TranscriptUpdatePayload) => void
  >();
  private statusHandlers = new Set<(payload: SessionStatusPayload) => void>();
  private audioLevelHandlers = new Set<(payload: AudioLevelPayload) => void>();
  private clickThroughHandlers = new Set<(locked: boolean) => void>();
  private settingsHandlers = new Set<(settings: AppSettings) => void>();
  private overlayVisibilityHandlers = new Set<(visible: boolean) => void>();
  private openSettingsHandlers = new Set<() => void>();

  async listAudioSources(): Promise<AudioSourceInfo[]> {
    this.listAudioSourcesCalls += 1;
    return [...this.audioSources];
  }

  async getSettings(): Promise<AppSettings> {
    return cloneSettings(this.settings);
  }

  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    // Mirrors the backend: trims the folder and keeps the fields it owns.
    const saved = cloneSettings({
      ...settings,
      archiveDir: settings.archiveDir.trim() || DEFAULT_ARCHIVE_DIR,
      viewMode: this.settings.viewMode,
      viewModeBounds: this.settings.viewModeBounds,
      hideFromScreenShare: this.settings.hideFromScreenShare,
      shortcuts: this.settings.shortcuts,
    });
    this.settings = saved;
    this.updateSettingsCalls.push(cloneSettings(saved));
    return cloneSettings(saved);
  }

  async updateShortcuts(shortcuts: ShortcutSettings): Promise<AppSettings> {
    this.updateShortcutsCalls.push({ ...shortcuts });
    if (this.updateShortcutsError) {
      throw new Error(this.updateShortcutsError);
    }
    this.settings = cloneSettings({
      ...this.settings,
      shortcuts: { ...shortcuts },
    });
    this.emitSettingsChanged(this.settings);
    return cloneSettings(this.settings);
  }

  async onSettingsChanged(
    handler: (settings: AppSettings) => void
  ): Promise<UnlistenFn> {
    this.settingsHandlers.add(handler);
    return () => {
      this.settingsHandlers.delete(handler);
    };
  }

  async setViewMode(viewMode: ViewMode): Promise<AppSettings> {
    this.setViewModeCalls.push(viewMode);
    return this.applyViewMode(viewMode);
  }

  async toggleMiniPill(): Promise<AppSettings> {
    this.toggleMiniPillCalls += 1;
    return this.applyViewMode(
      this.settings.viewMode === "miniPill" ? this.previousViewMode : "miniPill"
    );
  }

  private applyViewMode(viewMode: ViewMode): AppSettings {
    this.rememberViewMode(viewMode);
    this.settings = cloneSettings({ ...this.settings, viewMode });
    return cloneSettings(this.settings);
  }

  private rememberViewMode(next: ViewMode): void {
    if (next !== "miniPill") {
      this.previousViewMode = next;
    } else if (this.settings.viewMode !== "miniPill") {
      this.previousViewMode = this.settings.viewMode;
    }
  }

  async setClickThrough(locked: boolean): Promise<boolean> {
    this.setClickThroughCalls.push(locked);
    this.clickThrough = locked;
    this.emitClickThroughChanged(locked);
    return locked;
  }

  async onClickThroughChanged(
    handler: (locked: boolean) => void
  ): Promise<UnlistenFn> {
    this.clickThroughHandlers.add(handler);
    return () => {
      this.clickThroughHandlers.delete(handler);
    };
  }

  async setOverlayVisible(visible: boolean): Promise<boolean> {
    this.setOverlayVisibleCalls.push(visible);
    this.overlayVisible = visible;
    this.emitOverlayVisibilityChanged(visible);
    return visible;
  }

  async onOverlayVisibilityChanged(
    handler: (visible: boolean) => void
  ): Promise<UnlistenFn> {
    this.overlayVisibilityHandlers.add(handler);
    return () => {
      this.overlayVisibilityHandlers.delete(handler);
    };
  }

  async onOpenSettingsRequested(handler: () => void): Promise<UnlistenFn> {
    this.openSettingsHandlers.add(handler);
    return () => {
      this.openSettingsHandlers.delete(handler);
    };
  }

  async setContentProtected(enabled: boolean): Promise<AppSettings> {
    this.setContentProtectedCalls.push(enabled);
    this.settings = cloneSettings({
      ...this.settings,
      hideFromScreenShare: enabled,
    });
    return cloneSettings(this.settings);
  }

  async getSessionStatus(): Promise<SessionStatusPayload> {
    return { ...this.status };
  }

  async getTranscriptSnapshot(): Promise<TranscriptSnapshotPayload> {
    this.getTranscriptSnapshotCalls += 1;
    return {
      ...this.transcriptSnapshot,
      turns: this.transcriptSnapshot.turns.map((turn) => ({ ...turn })),
    };
  }

  async startSession(): Promise<SessionStatusPayload> {
    this.startCalls.push(cloneSettings(this.settings));
    if (this.startError) {
      throw new Error(this.startError);
    }
    this.nextSessionId = Math.max(
      this.nextSessionId + 1,
      this.transcriptSnapshot.sessionId + 1
    );
    const sessionId = this.nextSessionId;
    this.transcriptSnapshot = {
      sessionId,
      revision: 0,
      turns: [],
      othersLive: "",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    };
    this.emitTranscriptUpdate({
      sessionId,
      revision: 0,
      removedTurnIds: [],
      addedTurns: [],
      othersLive: "",
      youLive: "",
      othersPartial: "",
      youPartial: "",
    });
    this.status = {
      state: "listening",
      remoteSource: this.settings.remoteSource,
      localSource: this.settings.localSourceEnabled
        ? (this.settings.localSource ?? "Built-in Microphone")
        : null,
      error: null,
      lastArchive: null,
    };
    this.emitSessionStatus(this.status);
    return { ...this.status };
  }

  async stopSession(): Promise<SessionStatusPayload> {
    this.stopCalls += 1;
    this.status = {
      state: "idle",
      remoteSource: null,
      localSource: null,
      error: null,
      lastArchive: this.nextStopArchive,
    };
    this.emitSessionStatus(this.status);
    return { ...this.status };
  }

  async onTranscriptUpdate(
    handler: (payload: TranscriptUpdatePayload) => void
  ): Promise<UnlistenFn> {
    this.transcriptHandlers.add(handler);
    return () => {
      this.transcriptHandlers.delete(handler);
    };
  }

  async onSessionStatus(
    handler: (payload: SessionStatusPayload) => void
  ): Promise<UnlistenFn> {
    this.statusHandlers.add(handler);
    return () => {
      this.statusHandlers.delete(handler);
    };
  }

  async onAudioLevel(
    handler: (payload: AudioLevelPayload) => void
  ): Promise<UnlistenFn> {
    this.audioLevelHandlers.add(handler);
    return () => {
      this.audioLevelHandlers.delete(handler);
    };
  }

  async copyToClipboard(text: string): Promise<void> {
    this.copiedTexts.push(text);
  }

  async openArchiveDir(path?: string): Promise<void> {
    this.openArchiveDirCalls.push(path);
  }

  async startDragging(): Promise<void> {
    this.dragCalls += 1;
  }

  emitTranscriptUpdate(payload: TranscriptUpdatePayload): void {
    for (const handler of this.transcriptHandlers) {
      handler(payload);
    }
  }

  emitSessionStatus(payload: SessionStatusPayload): void {
    this.status = { ...payload };
    for (const handler of this.statusHandlers) {
      handler({ ...payload });
    }
  }

  emitAudioLevel(payload: AudioLevelPayload): void {
    for (const handler of this.audioLevelHandlers) {
      handler({ ...payload });
    }
  }

  emitClickThroughChanged(locked: boolean): void {
    this.clickThrough = locked;
    for (const handler of this.clickThroughHandlers) {
      handler(locked);
    }
  }

  emitSettingsChanged(settings: AppSettings): void {
    this.rememberViewMode(settings.viewMode);
    this.settings = cloneSettings(settings);
    for (const handler of this.settingsHandlers) {
      handler(cloneSettings(this.settings));
    }
  }

  emitOverlayVisibilityChanged(visible: boolean): void {
    this.overlayVisible = visible;
    for (const handler of this.overlayVisibilityHandlers) {
      handler(visible);
    }
  }

  emitOpenSettingsRequested(): void {
    for (const handler of this.openSettingsHandlers) {
      handler();
    }
  }
}
