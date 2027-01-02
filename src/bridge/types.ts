export type Speaker = "Others" | "You";

export type SessionState = "idle" | "listening" | "finalizing" | "error";

export type ViewMode = "compactBar" | "transcriptSidebar" | "miniPill";

export interface WindowBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ViewModeBounds {
  compactBar: WindowBounds | null;
  transcriptSidebar: WindowBounds | null;
  miniPill: WindowBounds | null;
}

export interface AudioSourceInfo {
  name: string;
  isDefault: boolean;
}

export interface SessionArchiveInfo {
  directory: string;
  markdownPath: string;
  jsonPath: string;
  audioPath: string | null;
}

export interface ShortcutSettings {
  toggleSession: string;
  toggleOverlay: string;
  toggleMiniPill: string;
  unlockClickThrough: string;
}

export interface AppSettings {
  remoteSource: string;
  localSourceEnabled: boolean;
  localSource: string | null;
  showYouInCompactBar: boolean;
  contextWords: string[];
  fontSize: number;
  backgroundOpacity: number;
  viewMode: ViewMode;
  hideFromScreenShare: boolean;
  viewModeBounds: ViewModeBounds;
  archiveDir: string;
  saveAudioWav: boolean;
  shortcuts: ShortcutSettings;
}

export const DEFAULT_REMOTE_SOURCE = "BlackHole 2ch";
export const DEFAULT_ARCHIVE_DIR = "~/Documents/TinyCaptions";
export const MIN_FONT_SIZE = 10;
export const MAX_FONT_SIZE = 48;
export const FONT_SIZE_STEP = 2;

export const DEFAULT_SHORTCUTS: ShortcutSettings = {
  toggleSession: "CommandOrControl+Shift+L",
  toggleOverlay: "CommandOrControl+Shift+H",
  toggleMiniPill: "CommandOrControl+Shift+M",
  unlockClickThrough: "CommandOrControl+Shift+U",
};

export const DEFAULT_VIEW_MODE_BOUNDS: ViewModeBounds = {
  compactBar: null,
  transcriptSidebar: null,
  miniPill: null,
};

export const DEFAULT_SETTINGS: AppSettings = {
  remoteSource: DEFAULT_REMOTE_SOURCE,
  localSourceEnabled: true,
  localSource: null,
  showYouInCompactBar: true,
  contextWords: [],
  fontSize: 18,
  backgroundOpacity: 0.86,
  viewMode: "compactBar",
  hideFromScreenShare: true,
  viewModeBounds: { ...DEFAULT_VIEW_MODE_BOUNDS },
  archiveDir: DEFAULT_ARCHIVE_DIR,
  saveAudioWav: true,
  shortcuts: { ...DEFAULT_SHORTCUTS },
};

export interface SessionStatusPayload {
  state: SessionState;
  remoteSource: string | null;
  localSource: string | null;
  error: string | null;
  lastArchive?: SessionArchiveInfo | null;
}

export interface TranscriptTurn {
  id: number;
  speaker: Speaker;
  text: string;
  start: number;
  end: number;
}

export interface TranscriptUpdatePayload {
  sessionId: number;
  revision: number;
  removedTurnIds: number[];
  addedTurns: TranscriptTurn[];
  othersLive: string;
  youLive: string;
  othersPartial: string;
  youPartial: string;
}

export interface TranscriptSnapshotPayload {
  sessionId: number;
  revision: number;
  turns: TranscriptTurn[];
  othersLive: string;
  youLive: string;
  othersPartial: string;
  youPartial: string;
}

export const EMPTY_TRANSCRIPT: TranscriptSnapshotPayload = {
  sessionId: 0,
  revision: 0,
  turns: [],
  othersLive: "",
  youLive: "",
  othersPartial: "",
  youPartial: "",
};

export interface AudioLevelPayload {
  others: number;
  you: number;
}

export type UnlistenFn = () => void;
