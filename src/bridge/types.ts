export type Speaker = "Others" | "You";

export type SessionState = "idle" | "listening" | "finalizing" | "error";

export interface AudioSourceInfo {
  name: string;
  isDefault: boolean;
}

export interface StartSessionOptions {
  remoteSource?: string;
}

export interface SessionStatusPayload {
  state: SessionState;
  remoteSource: string | null;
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
