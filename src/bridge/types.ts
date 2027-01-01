export type Speaker = "Others" | "You";

export type SessionState = "idle" | "listening" | "finalizing" | "error";

export interface AudioSourceInfo {
  name: string;
  isDefault: boolean;
}

export interface StartSessionOptions {
  remoteSource?: string;
  localSourceEnabled?: boolean;
  localSource?: string | null;
  contextWords?: string[];
}

export interface AppSettings {
  remoteSource: string;
  localSourceEnabled: boolean;
  localSource: string | null;
  showYouInCompactBar: boolean;
  contextWords: string[];
  fontSize: number;
  backgroundOpacity: number;
}

export const DEFAULT_REMOTE_SOURCE = "BlackHole 2ch";

export const DEFAULT_SETTINGS: AppSettings = {
  remoteSource: DEFAULT_REMOTE_SOURCE,
  localSourceEnabled: false,
  localSource: null,
  showYouInCompactBar: true,
  contextWords: [],
  fontSize: 18,
  backgroundOpacity: 0.86,
};

export interface SessionStatusPayload {
  state: SessionState;
  remoteSource: string | null;
  localSource: string | null;
  error: string | null;
}

export interface TranscriptWord {
  text: string;
  start: number;
  end: number;
  join: boolean;
}

export interface TranscriptTurn {
  id: number;
  speaker: Speaker;
  text: string;
  start: number;
  end: number;
  words: TranscriptWord[];
}

export interface TranscriptUpdatePayload {
  othersLive: string;
  youLive: string;
  turns: TranscriptTurn[];
}

export type UnlistenFn = () => void;
