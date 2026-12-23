/** デッキの動作 (Rust の TapeMode) */
export type TapeMode = "play" | "cue" | "review" | "still" | "stop";

/** 動画ファイルの再生状態 (ファイル以外は duration が null) */
export type PlaybackInfo = {
  position: number;
  duration: number | null;
  paused: boolean;
  mode: TapeMode;
  /** トラッキングのずれ [トラック] (手動の調整を含む) */
  tracking: number;
  /** トラッキングの自動補正中 */
  auto_tracking: boolean;
};
