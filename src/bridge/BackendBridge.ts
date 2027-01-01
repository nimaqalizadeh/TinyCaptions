import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AudioSourceInfo,
  SessionStatusPayload,
  StartSessionOptions,
  TranscriptUpdatePayload,
  UnlistenFn,
} from "./types";

export const EVENT_TRANSCRIPT_UPDATE = "transcript-update";
export const EVENT_SESSION_STATUS = "session-status";

export interface BackendBridge {
  listAudioSources(): Promise<AudioSourceInfo[]>;
  getSessionStatus(): Promise<SessionStatusPayload>;
  startSession(options?: StartSessionOptions): Promise<SessionStatusPayload>;
  stopSession(): Promise<SessionStatusPayload>;
  onTranscriptUpdate(
    handler: (payload: TranscriptUpdatePayload) => void
  ): Promise<UnlistenFn>;
  onSessionStatus(
    handler: (payload: SessionStatusPayload) => void
  ): Promise<UnlistenFn>;
  startDragging(): Promise<void>;
}

export class TauriBackendBridge implements BackendBridge {
  async listAudioSources(): Promise<AudioSourceInfo[]> {
    return invoke<AudioSourceInfo[]>("list_audio_sources");
  }

  async getSessionStatus(): Promise<SessionStatusPayload> {
    return invoke<SessionStatusPayload>("get_session_status");
  }

  async startSession(
    options?: StartSessionOptions
  ): Promise<SessionStatusPayload> {
    return invoke<SessionStatusPayload>("start_session", {
      remoteSource: options?.remoteSource ?? null,
    });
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

  async startDragging(): Promise<void> {
    await getCurrentWindow().startDragging();
  }
}
