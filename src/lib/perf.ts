// パフォーマンスグラフの区間・色・取得間隔。ステータスバーと時系列パネルで共有する。

/** 積み上げの順序 (ステータスバーの帯と時系列で同じ) */
export const PERF_KEYS = ["camera", "encode", "tape", "rf", "decode", "capture", "crt"] as const;
export type PerfKey = (typeof PERF_KEYS)[number];

/** 区間の色 (CSS でも同じ値を使わず、ここから引く) */
export const PERF_COLORS: Record<PerfKey, string> = {
  camera: "#6da7ff",
  encode: "#b78cff",
  tape: "#e6a34a",
  rf: "#f0d35c",
  decode: "#5ec8d5",
  capture: "#75c98b",
  crt: "#ef7885",
};

/** 1 フィールドの処理時間 (Stats の部分集合) */
export type PerfStats = {
  camera_ms: number;
  encode_ms: number;
  tape_ms: number;
  rf_ms: number;
  decode_ms: number;
  capture_ms: number;
  crt_ms: number;
};

/** 1 回ぶんの取得値。ms は PERF_KEYS と同じ並び、t は performance.now() */
export type PerfSample = { t: number; ms: number[] };

const pos = (v: number) => (Number.isFinite(v) && v > 0 ? v : 0);

/** 各区間の処理時間 (負・非数は 0 にする) */
export function perfMs(s: PerfStats): number[] {
  return [pos(s.camera_ms), pos(s.encode_ms), pos(s.tape_ms), pos(s.rf_ms), pos(s.decode_ms), pos(s.capture_ms), pos(s.crt_ms)];
}

/** グラフメニューで選べる取得間隔 [ms] */
export const PERF_INTERVALS = [100, 250, 500, 1000, 2000] as const;

/** 時系列に残す時間 [ms] */
export const PERF_WINDOW_MS = 60_000;
