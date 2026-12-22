// 再生輝度 EQ の周波数特性。crates/rarvs-core/src/filter.rs の Biquad と同じ式 (RBJ biquad) で計算し、
// グラフが実際に掛かるフィルタと一致するようにする。

export type EqKind = "peaking" | "low_shelf" | "high_shelf";
export type EqBand = { kind: EqKind; freq_mhz: number; gain_db: number; q: number };

/** 映像信号のサンプリング周波数 (4fsc) [MHz] */
export const SAMPLE_RATE_MHZ = { ntsc: 14.318182, pal: 17.734475 } as const;

type Coeffs = [b0: number, b1: number, b2: number, a0: number, a1: number, a2: number];

function shelf(high: boolean, fc: number, q: number, gainDb: number, fs: number): Coeffs {
  const w = (2 * Math.PI * Math.min(fc, 0.45 * fs)) / fs;
  const a = 10 ** (gainDb / 40);
  const sa = (2 * Math.sqrt(a) * Math.sin(w)) / (2 * q);
  const c = high ? Math.cos(w) : -Math.cos(w);
  const sign = high ? 1 : -1;
  return [
    a * (a + 1 + (a - 1) * c + sa),
    sign * -2 * a * (a - 1 + (a + 1) * c),
    a * (a + 1 + (a - 1) * c - sa),
    a + 1 - (a - 1) * c + sa,
    sign * 2 * (a - 1 - (a + 1) * c),
    a + 1 - (a - 1) * c - sa,
  ];
}

function peaking(fc: number, q: number, gainDb: number, fs: number): Coeffs {
  const w = (2 * Math.PI * Math.min(fc, 0.45 * fs)) / fs;
  const a = 10 ** (gainDb / 40);
  const alpha = Math.sin(w) / (2 * q);
  const b1 = -2 * Math.cos(w);
  return [1 + alpha * a, b1, 1 - alpha * a, 1 + alpha / a, b1, 1 - alpha / a];
}

function responseDb([b0, b1, b2, a0, a1, a2]: Coeffs, f: number, fs: number): number {
  const w = (2 * Math.PI * f) / fs;
  const power = (x: number, y: number, z: number) =>
    (x + y * Math.cos(w) + z * Math.cos(2 * w)) ** 2 + (y * Math.sin(w) + z * Math.sin(2 * w)) ** 2;
  return 10 * Math.log10(Math.max(power(b0, b1, b2) / power(a0, a1, a2), 1e-12));
}

/** 1 バンドの利得 [dB] */
export function bandDb(b: EqBand, f: number, fs: number): number {
  if (Math.abs(b.gain_db) < 1e-4) return 0;
  const c = b.kind === "peaking" ? peaking(b.freq_mhz, b.q, b.gain_db, fs) : shelf(b.kind === "high_shelf", b.freq_mhz, b.q, b.gain_db, fs);
  return responseDb(c, f, fs);
}

/** 「再生ピーキング」(2 MHz のハイシェルフ、Q = 1/√2) の利得 [dB] */
export function sharpnessDb(gainDb: number, f: number, fs: number): number {
  return bandDb({ kind: "high_shelf", freq_mhz: 2, gain_db: gainDb, q: Math.SQRT1_2 }, f, fs);
}
