import type { BackendBridge } from "./BackendBridge";
import {
  DEFAULT_SETTINGS,
  type AppSettings,
  type AudioLevelPayload,
  type AudioSourceInfo,
  type SessionArchiveInfo,
  type SessionStatusPayload,
  type ShortcutSettings,
  type SidebarDock,
  type SnapPreset,
  type StartSessionOptions,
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
  public snapWindowCalls: SnapPreset[] = [];
  public setSidebarDockCalls: SidebarDock[] = [];
  public setClickThroughCalls: boolean[] = [];
  public setOverlayVisibleCalls: boolean[] = [];
  public setContentProtectedCalls: boolean[] = [];
  public startCalls: Array<StartSessionOptions | undefined> = [];
  public stopCalls = 0;
  public dragCalls = 0;
  public copiedTexts: string[] = [];
  public nextStopArchive: SessionArchiveInfo | null = null;
  public startError: string | null = null;
  public updateShortcutsError: string | null = null;
  public clickThrough = false;
  public overlayVisible = true;

  private status: SessionStatusPayload = {
    state: "idle",
    remoteSource: null,
    localSource: null,
    error: null,
    lastArchive: null,
  };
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
    const saved = cloneSettings(settings);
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
    this.settings = cloneSettings({ ...this.settings, viewMode });
    return cloneSettings(this.settings);
  }

  async snapWindow(preset: SnapPreset): Promise<AppSettings> {
    this.snapWindowCalls.push(preset);
    this.settings = cloneSettings({
      ...this.settings,
      snapPreset: preset,
      viewMode: "compactBar",
    });
    return cloneSettings(this.settings);
  }

  async setSidebarDock(dock: SidebarDock): Promise<AppSettings> {
    this.setSidebarDockCalls.push(dock);
    this.settings = cloneSettings({ ...this.settings, sidebarDock: dock });
    return cloneSettings(this.settings);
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

  async startSession(
    options?: StartSessionOptions
  ): Promise<SessionStatusPayload> {
    this.startCalls.push(options);
    if (this.startError) {
      throw new Error(this.startError);
    }
    const localEnabled =
      options?.localSourceEnabled ?? this.settings.localSourceEnabled;
    const resolvedLocal = localEnabled
      ? (options?.localSource ?? this.settings.localSource ?? "Built-in Microphone")
      : null;
    this.status = {
      state: "listening",
      remoteSource: options?.remoteSource ?? this.settings.remoteSource,
      localSource: resolvedLocal,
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
