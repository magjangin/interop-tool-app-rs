export type GameStatus =
  | "overflowConfirmed"
  | "patchedButFailed"
  | "needsPatch"
  | "patchedPending"
  | "patchedReady"
  | "otherError"
  | "notApplicable"
  | "noLoader"
  | "notAffected";

export interface GameReport {
  name: string;
  gameDir: string;
  is32Bit: boolean;
  hasLoader: boolean;
  loaderVersion: string | null;
  interopVersion: string | null;
  status: GameStatus;
  canPatch: boolean;
  canRollback: boolean;
  hasLog: boolean;
}

export interface ScanResult {
  folderCount: number;
  reports: GameReport[];
}

export interface ScanProgress {
  done: number;
  total: number;
}

export interface ModifyOutcome {
  gameDir: string;
  success: boolean;
  message: string;
  report: GameReport | null;
}
