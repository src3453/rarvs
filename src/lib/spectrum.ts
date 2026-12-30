// 1 ラインの信号の周波数スペクトル (オシロスコープの FFT 表示)。

/** FFT の長さ。1 ライン (最大 1135 標本) を 0 で埋めて使う */
export const FFT_SIZE = 2048;

const COS = Float64Array.from({ length: FFT_SIZE / 2 }, (_, k) => Math.cos((2 * Math.PI * k) / FFT_SIZE));
const SIN = Float64Array.from({ length: FFT_SIZE / 2 }, (_, k) => -Math.sin((2 * Math.PI * k) / FFT_SIZE));

/** その場で計算する基数 2 の FFT */
function fft(re: Float64Array, im: Float64Array) {
  const n = FFT_SIZE;
  for (let i = 1, j = 0; i < n; i++) {
    let bit = n >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) {
      [re[i], re[j]] = [re[j], re[i]];
      [im[i], im[j]] = [im[j], im[i]];
    }
  }
  for (let len = 2; len <= n; len <<= 1) {
    const half = len >> 1;
    const step = n / len;
    for (let i = 0; i < n; i += len) {
      for (let k = 0; k < half; k++) {
        const [c, s] = [COS[k * step], SIN[k * step]];
        const [a, b] = [i + k, i + k + half];
        const x = re[b] * c - im[b] * s;
        const y = re[b] * s + im[b] * c;
        re[b] = re[a] - x;
        im[b] = im[a] - y;
        re[a] += x;
        im[a] += y;
      }
    }
  }
}

/**
 * ハン窓を掛けた片側のパワースペクトル (`FFT_SIZE / 2 + 1` 点)。直流は除く。
 * 振幅 50 (100 IRE p-p) の正弦波のピークが 1 (0 dB) になる
 */
export function powerSpectrum(x: ArrayLike<number>): Float64Array {
  const n = Math.min(x.length, FFT_SIZE);
  const re = new Float64Array(FFT_SIZE);
  const im = new Float64Array(FFT_SIZE);
  const win = (i: number) => 0.5 - 0.5 * Math.cos((2 * Math.PI * (i + 0.5)) / n);
  let [sum, weight] = [0, 0];
  for (let i = 0; i < n; i++) {
    sum += x[i] * win(i);
    weight += win(i);
  }
  const mean = sum / weight;
  for (let i = 0; i < n; i++) re[i] = (x[i] - mean) * win(i);
  fft(re, im);
  const scale = 2 / weight / 50;
  return Float64Array.from({ length: FFT_SIZE / 2 + 1 }, (_, k) => (re[k] * re[k] + im[k] * im[k]) * scale * scale);
}

export const toDb = (power: number) => 10 * Math.log10(Math.max(power, 1e-20));
