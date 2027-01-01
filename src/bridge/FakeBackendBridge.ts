import type { BackendBridge } from "./BackendBridge";
import {
  DEFAULT_SETTINGS,
  type AppSettings,
  type AudioSourceInfo,
  type SessionStatusPayload,
  type StartSessionOptions,
  type TranscriptUpdatePayload,
  type UnlistenFn,
} from "./types";

export class FakeBackendBridge implements BackendBridge {
  public audioSources: AudioSourceInfo[] = [
    { name: "BlackHole 2ch", isDefault: false },
    { name: "Built-in Microphone", isDefault: true },
  ];
  public settings: AppSettings = {
    ...DEFAULT_SETTINGS,
    contextWords: [...DEFAULT_SETTINGS.contextWords],
  };
  public listAudioSourcesCalls = 0;
  public updateSettingsCalls: AppSettings[] = [];
  public startCalls: Array<StartSessionOptions | undefined> = [];
  public stopCalls = 0;
  public dragCalls = 0;
  public startError: string | null = null;

  private status: SessionStatusPayload = {
    state: "idle",
    remoteSource: null,
    localSource: null,
    error: null,
  };
  private transcriptHandlers = new Set<
    (payload: TranscriptUpdatePayload) => void
  >();
  private statusHandlers = new Set<(payload: SessionStatusPayload) => void>();

  async listAudioSources(): Promise<AudioSourceInfo[]> {
    this.listAudioSourcesCalls += 1;
    return [...this.audioSources];
  }

  async getSettings(): Promise<AppSettings> {
    return {
      ...this.settings,
      contextWords: [...this.settings.contextWords],
    };
  }

  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    const saved: AppSettings = {
      ...settings,
      contextWords: [...settings.contextWords],
    };
    this.settings = saved;
    this.updateSettingsCalls.push({
      ...saved,
      contextWords: [...saved.contextWords],
    });
    return {
      ...saved,
      contextWords: [...saved.contextWords],
    };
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
}
