import type { BackendBridge } from "./BackendBridge";
import {
  DEFAULT_SETTINGS,
  type AppSettings,
  type AudioSourceInfo,
  type SessionArchiveInfo,
  type SessionStatusPayload,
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
  };
}

export class FakeBackendBridge implements BackendBridge {
  public audioSources: AudioSourceInfo[] = [
    { name: "BlackHole 2ch", isDefault: false },
    { name: "Built-in Microphone", isDefault: true },
  ];
  public settings: AppSettings = cloneSettings(DEFAULT_SETTINGS);
  public listAudioSourcesCalls = 0;
  public updateSettingsCalls: AppSettings[] = [];
  public setViewModeCalls: ViewMode[] = [];
  public snapWindowCalls: SnapPreset[] = [];
  public setSidebarDockCalls: SidebarDock[] = [];
  public setClickThroughCalls: boolean[] = [];
  public setContentProtectedCalls: boolean[] = [];
  public startCalls: Array<StartSessionOptions | undefined> = [];
  public stopCalls = 0;
  public dragCalls = 0;
  public copiedTexts: string[] = [];
  public nextStopArchive: SessionArchiveInfo | null = null;
  public startError: string | null = null;
  public clickThrough = false;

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
  private clickThroughHandlers = new Set<(locked: boolean) => void>();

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

  async copyToClipboard(text: string): Promise<void> {
    this.copiedTexts.push(text);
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

  emitClickThroughChanged(locked: boolean): void {
    this.clickThrough = locked;
    for (const handler of this.clickThroughHandlers) {
      handler(locked);
    }
  }
}
