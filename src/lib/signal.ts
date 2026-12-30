// 取り込んだ信号のファイル (Rust 側の rarvs-signalfile と signal.rs に対応する型)
import type { Standard } from "#lib/params.ts";

export type SignalKind = "composite" | "rf" | "tbc";
export type SampleFormat = "u8" | "s8" | "u16" | "s16" | "packed10" | "flac";
export type Levels = { mode: "auto" } | { mode: "fixed"; lo: number; hi: number };
export type RfParams = {
  sync_mhz: number;
  white_mhz: number;
  video_bw_mhz: number;
  t1_us: number;
  t2_us: number;
  color_under_khz: number;
};
export type SignalSpec = {
  path: string;
  kind: SignalKind;
  standard: Standard;
  sample: SampleFormat;
  sample_rate: number;
  channels: number;
  channel: number;
  invert: boolean;
  levels: Levels;
  rf: RfParams;
  chroma: string | null;
  through_tape: boolean;
};
export type Medium = { id: string; standard: Standard; rf: RfParams };
export type FileInfo = { bytes: number; flac: { rate: number; channels: number; bits: number; total: number | null } | null; spec: SignalSpec };
export type Quality = { lines: number; vsync: boolean; measured_rate: number; burst: number };
export type Preview = {
  width: number;
  height: number;
  duration: number | null;
  quality: Quality;
  /** 1 フィールドの復号にかかった時間と、実時間で再生できる時間 [ms] */
  ms: number;
  budget: number;
};

/** 開いたらウィザードに回す拡張子 */
export const SIGNAL_EXTS = ["s8", "u8", "r8", "s16", "u16", "r16", "raw", "cvbs", "rf", "lds", "ldf", "flac", "tbc"];
export const isSignalPath = (path: string) => SIGNAL_EXTS.includes(path.replace(/^.*\./s, "").toLowerCase());

/** `signal_preview` の戻り値: JSON の長さ (u32 LE)、JSON、RGBA */
export function parsePreview(buffer: ArrayBuffer): { info: Preview; image: ImageData } {
  const size = new DataView(buffer).getUint32(0, true);
  const info = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 4, size))) as Preview;
  return { info, image: new ImageData(new Uint8ClampedArray(buffer, 4 + size), info.width, info.height) };
}
