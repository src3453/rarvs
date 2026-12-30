// 垂直帰線区間の 1 ラインに何が載っているかを、波形から見分ける。
// 載せる位置は放送・ディスク・テープで違う (例: 24 ビットコードは LaserDisc のライン 16〜18 で、RARVS の VITC・VITS と重なる)
// ので、ライン番号からは決めない。形式は rarvs-composite の vbi.rs と rarvs-ld の vbi.rs を参照。
import type { Standard } from "#lib/params.ts";

export type VbiContent =
  | "blank"
  | "caption"
  | "vitc"
  | "vitsComposite"
  | "vitsMultiburst"
  | "virs"
  | "cgms"
  | "wss"
  | "teletext"
  | "ldCode24"
  | "ldCode40"
  | "ldWhiteFlag"
  | "halfPicture";

/** `line` は同期の立ち下がりから始まる 1 ライン [IRE]。見分けられなければ null */
export function identifyVbi(line: Float32Array, fs: number, standard: Standard): VbiContent | null {
  const ntsc = standard === "ntsc";
  const ls = line.length;
  const at = (us: number) => Math.min(ls, Math.max(0, Math.round(us * 1e-6 * fs)));
  // 副搬送波 1 周期 (4 標本) の平均で色を落とす
  const y = new Float32Array(ls);
  for (let n = 0; n < ls; n++) {
    const v = (k: number) => line[Math.min(ls - 1, Math.max(0, k))];
    y[n] = 0.125 * (v(n - 2) + v(n + 2)) + 0.25 * (v(n - 1) + v(n) + v(n + 1));
  }
  const stats = (d: Float32Array, from: number, to: number) => {
    const [a, b] = [at(from), at(to)];
    let [sum, sq, lo, hi] = [0, 0, Infinity, -Infinity];
    for (let n = a; n < b; n++) {
      sum += d[n];
      sq += d[n] * d[n];
      lo = Math.min(lo, d[n]);
      hi = Math.max(hi, d[n]);
    }
    const mean = sum / (b - a);
    return { mean, lo, hi, dev: Math.sqrt(Math.max(0, sq / (b - a) - mean * mean)) };
  };
  /** `from`〜`to` [µs] にある、周波数 `f` [Hz] の正弦波の振幅と、交流分に占める割合 (0〜1) */
  const tone = (from: number, to: number, f: number) => {
    const [a, b] = [at(from), at(to)];
    const { mean, dev } = stats(line, from, to);
    let [re, im] = [0, 0];
    for (let n = a; n < b; n++) {
      const th = (2 * Math.PI * f * n) / fs;
      re += (line[n] - mean) * Math.cos(th);
      im += (line[n] - mean) * Math.sin(th);
    }
    const amp = (2 * Math.hypot(re, im)) / (b - a);
    return { amp, share: (amp * amp) / 2 / Math.max(1e-6, dev * dev) };
  };

  const all = stats(y, 10.5, 60);
  if (stats(line, 10.5, 60).dev < 6 && Math.abs(all.mean) < 6) return "blank";

  const fh = fs / ls;
  const runIn = tone(11.5, 23, 32 * fh);
  if (ntsc && runIn.amp > 10 && runIn.share > 0.7) return "caption";

  // ランインは 1 と 0 の繰り返しなので、ビットレートの半分の正弦波になる。その後ろにデータが続く
  const clock = tone(ntsc ? 11 : 10.8, ntsc ? 12.8 : 12.2, ((ntsc ? 364 : 444) / 2) * fh);
  if (clock.amp > 12 && clock.share > 0.6 && stats(line, 16, 50).dev > 8) return "teletext";

  if (all.lo < 40 && all.hi > 40) {
    if (isVitc(y, fs, ntsc)) return "vitc";
    if (ntsc && isCgms(y, fs)) return "cgms";
    const biphase = biphaseCode(y, fs);
    if (biphase) return biphase;
  }
  if (!ntsc && tone(11.2, 16.6, 5e6 / 6).share > 0.6) return "wss";

  const flag = stats(y, 13, 15.5);
  const bar = stats(y, 14, 20);
  if (bar.lo > 80) {
    if (stats(y, 14, 58).lo > 80) return "ldWhiteFlag";
    const gap = ntsc ? stats(y, 31.2, 32.8) : stats(y, 23.2, 24.8);
    const steps = [44, 47, 50, 53, 56, 59].map((t) => stats(y, t - 0.6, t + 0.6).mean);
    const rising = steps.every((v, i) => i === 0 || v > steps[i - 1] - 3);
    if (gap.hi < 25 && rising && steps[5] - steps[0] > 50) return "vitsComposite";
  }
  if (flag.lo > 50) {
    // 同じ高さの台に載った、だんだん速くなる正弦波
    const [slow, fast] = [stats(line, 18, 23.5), stats(line, 31, 43)];
    /** 1 µs あたりに平均を横切る回数。休みの区間の雑音を数えないよう、平均から離れたときだけ見る */
    const crossings = (from: number, to: number, mean: number) => {
      let [c, side] = [0, 0];
      for (let n = at(from); n < at(to); n++) {
        const now = Math.abs(line[n] - mean) < 5 ? side : Math.sign(line[n] - mean);
        c += +(side * now < 0);
        side = now;
      }
      return c / (to - from);
    };
    const level = (v: number) => v > 25 && v < 65;
    if (level(slow.mean) && level(fast.mean) && slow.dev > 6 && fast.dev > 4 && crossings(18, 23.5, slow.mean) < 2.5 && crossings(31, 43, fast.mean) > 3) {
      return "vitsMultiburst";
    }
  }
  if (ntsc) {
    // 70 IRE の台に載った色、50 IRE、7.5 IRE (黒) の順
    const chroma = tone(14, 34, fs / 4);
    const [grey, black] = [stats(y, 38, 46), stats(y, 50, 58)];
    const near = (v: number, want: number) => Math.abs(v - want) < 10;
    if (chroma.amp > 8 && near(stats(y, 14, 34).mean, 70) && near(grey.mean, 50) && grey.dev < 5 && near(black.mean, 7.5) && black.dev < 5) return "virs";
  }
  const [left, right] = [stats(y, 10.5, 30), stats(y, 34, 58)];
  if (left.dev < 4 && Math.abs(left.mean) < 5 && right.mean > 6) return "halfPicture";
  return null;
}

/** しきい値を横切る位置 [標本]。最初は立ち上がり */
function edges(y: Float32Array, from: number, thr: number): number[] {
  const out: number[] = [];
  for (let n = from + 1; n < y.length; n++) {
    const [a, b] = [y[n - 1] - thr, y[n] - thr];
    if (a < 0 !== b < 0 && (out.length || b >= 0)) out.push(n - 1 + a / (a - b));
  }
  return out;
}

/** LaserDisc の 24 ビット (1 ビット 2 µs) と 40 ビット (1 µs) のコード。変わり目の間隔が、1 ビットかその半分だけになる */
function biphaseCode(y: Float32Array, fs: number): VbiContent | null {
  const e = edges(y, Math.round(9.5e-6 * fs), 50);
  if (e.length < 24) return null;
  const us = (n: number) => (n / fs) * 1e6;
  const total = us(e[e.length - 1] - e[0]);
  const fits = (bit: number) =>
    e.every((v, i) => {
      const d = i ? us(v - e[i - 1]) / bit : 1;
      return Math.abs(d - 0.5) < 0.2 || Math.abs(d - 1) < 0.2;
    });
  if (total > 45 && total < 49 && fits(2)) return "ldCode24";
  if (total > 37.5 && total < 41 && fits(1)) return "ldCode40";
  return null;
}

/** 最初の立ち上がりから、間隔 `bit` [標本] の NRZ を `count` ビット読む */
function nrz(y: Float32Array, fs: number, bit: number, count: number, thr: number): boolean[] | null {
  const start = edges(y, Math.round(9.5e-6 * fs), thr)[0];
  if (start === undefined || start + bit * count > y.length) return null;
  return Array.from({ length: count }, (_, k) => y[Math.round(start + (k + 0.5) * bit)] > thr);
}

/** VITC: 10 ビットごとの同期ビット (1, 0) と CRC (x⁸ + 1) が合うか */
function isVitc(y: Float32Array, fs: number, ntsc: boolean): boolean {
  const b = nrz(y, fs, y.length / (ntsc ? 115 : 116), 90, 40);
  if (!b) return false;
  for (let g = 0; g < 9; g++) if (!b[10 * g] || b[10 * g + 1]) return false;
  for (let i = 0; i < 8; i++) {
    let sum = false;
    for (let k = i; k < 90; k += 8) sum = sum !== b[k];
    if (sum) return false;
  }
  return true;
}

/** CGMS-A (IEC 61880): 基準ビット (1, 0) と CRC-6 (x⁶ + x + 1) が合うか */
function isCgms(y: Float32Array, fs: number): boolean {
  const b = nrz(y, fs, 32, 22, 35);
  if (!b || !b[0] || b[1]) return false;
  let r = 0x3f;
  for (const bit of b.slice(2, 16)) {
    const fb = +bit ^ (r >> 5);
    r = ((r << 1) & 0x3f) ^ (fb ? 3 : 0);
  }
  return b.slice(16).every((bit, i) => +bit === ((r >> (5 - i)) & 1));
}
