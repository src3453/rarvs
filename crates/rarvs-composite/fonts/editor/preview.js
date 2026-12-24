// 映像での見え方。RARVS の OSD (src/osd/face.rs、mod.rs) と同じ大きさ・縁取り・影で描き、映像信号の帯域でぼかす
import { HEIGHT } from "./font.js";

/** 横 754 サンプル × 480 ライン (NTSC) の映像の、正方形の画素 1 つぶんの幅 [サンプル] */
const ASPECT = 754 / 640;
/** 副搬送波の 4 倍 [MHz] */
const RATE = 14.318;

/** 幅 u のマス n 個 (原点 0) と、1 画素ずつの格子の重なり */
function weights(n, u) {
  return Array.from({ length: Math.ceil(n * u - 1e-4) }, (_, t) => {
    const out = [];
    for (let k = Math.floor(t / u); k < Math.min(n, Math.ceil((t + 1) / u)); k++) {
      const a = Math.min(t + 1, (k + 1) * u) - Math.max(t, k * u);
      if (a > 1e-6) out.push([k, a]);
    }
    return out;
  });
}

/** 文を 1 枚の濃さの画像にする。`size` は RARVS の文字の大きさ */
function layout(glyphs, size, x0, y0, w, h) {
  const uh = 0.75 * size, uw = uh * ASPECT, mask = new Float32Array(w * h), wy = weights(HEIGHT, uh);
  let x = x0;
  for (const g of glyphs) {
    const wx = weights(g.w, uw);
    wy.forEach((ys, j) => wx.forEach((xs, i) => {
      let a = 0;
      for (const [r, b] of ys) for (const [c, d] of xs) if (g.rows[r][c]) a += b * d;
      const px = x + i, py = y0 + j;
      if (px >= 0 && py >= 0 && px < w && py < h) mask[py * w + px] = Math.max(mask[py * w + px], Math.min(1, a));
    }));
    x += Math.round(g.w * uw);
  }
  return mask;
}

/** 縁取り: 横 2 サンプル、縦 2 ラインだけ太らせる */
function dilate(m, w, h) {
  const spread = (src, step, count, lines, next) => {
    const out = new Float32Array(src.length);
    for (let l = 0; l < lines; l++) for (let i = 0; i < count; i++) {
      let v = 0;
      for (let k = Math.max(0, i - 2); k <= Math.min(count - 1, i + 2); k++) v = Math.max(v, src[l * next + k * step]);
      out[l * next + i * step] = v;
    }
    return out;
  };
  return spread(spread(m, 1, w, h, w), w, h, w, 1);
}

/** 横にぼかす。`mhz` は、振幅が約 0.7 倍になる周波数 */
function blur(p, w, h, mhz) {
  const s = (0.1325 * RATE) / mhz, r = Math.ceil(3 * s), out = new Float32Array(p.length);
  const taps = Array.from({ length: 2 * r + 1 }, (_, i) => Math.exp(-((i - r) ** 2) / (2 * s * s)));
  const total = taps.reduce((a, b) => a + b);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let v = 0;
    for (let k = -r; k <= r; k++) v += taps[k + r] * p[y * w + Math.min(w - 1, Math.max(0, x + k))];
    out[y * w + x] = v / total;
  }
  return out;
}

const SIGNALS = { composite: { y: 4.2, c: 1.0, sharp: 0 }, vhs: { y: 3.0, c: 0.4, sharp: 0.7 } };

/** 映像信号の帯域に落とす。`rgb` は 0..1 の 3 面 */
function degrade(rgb, w, h, { y, c, sharp }) {
  const mix = (a, b, d) => rgb[0].map((r, i) => a * r + b * rgb[1][i] + d * rgb[2][i]);
  let Y = blur(mix(0.299, 0.587, 0.114), w, h, y);
  if (sharp) {
    // デッキの輪郭補正。細い画の両脇に、反対の明るさの筋が付く
    const soft = blur(Y, w, h, 1.5);
    Y = Y.map((v, i) => v + sharp * (v - soft[i]));
  }
  let [I, Q] = [blur(mix(0.5959, -0.2746, -0.3213), w, h, c), blur(mix(0.2115, -0.5227, 0.3112), w, h, c)];
  if (sharp) {
    // 色は、同じフィールドの 1 本上のラインと混ざる
    const comb = (p) => p.map((v, i) => (v + p[i >= 2 * w ? i - 2 * w : i]) / 2);
    [I, Q] = [comb(I), comb(Q)];
  }
  return [[0.956, 0.619], [-0.272, -0.647], [-1.106, 1.703]].map(([i, q]) => Y.map((v, k) => v + i * I[k] + q * Q[k]));
}

const BARS = ["#bfbfbf", "#bfbf00", "#00bfbf", "#00bf00", "#bf00bf", "#bf0000", "#0000bf"];
const channel = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);

/**
 * `glyphs` を canvas に描く。look は { color, edge, shadow (なければ null), size, back, image, signal }。
 * 映像の 1 ラインを画面の 2 画素で見せる
 */
export function render(canvas, glyphs, look) {
  const { size } = look, uw = 0.75 * size * ASPECT;
  const w = Math.max(480, glyphs.reduce((n, g) => n + Math.round(g.w * uw), 0) + 64), h = 12 * size + 48;
  Object.assign(canvas, { width: w, height: h });
  canvas.style.width = `${Math.round((w / ASPECT) * 2)}px`;
  canvas.style.height = `${h * 2}px`;
  const g = canvas.getContext("2d", { willReadFrequently: true });
  if (look.back === "bars") BARS.forEach((c, i) => {
    g.fillStyle = c;
    g.fillRect(Math.round((i * w) / 7), 0, Math.ceil(w / 7) + 1, h);
  });
  else if (look.back === "image" && look.image) {
    // 画面いっぱいに置いたときの、左上の部分
    const s = Math.max(754 / ASPECT / look.image.width, 480 / look.image.height);
    g.drawImage(look.image, 0, 0, Math.max(w, look.image.width * s * ASPECT), look.image.height * s);
  } else {
    g.fillStyle = look.back === "image" ? "#a0a09c" : look.back;
    g.fillRect(0, 0, w, h);
  }
  const picture = g.getImageData(0, 0, w, h), d = picture.data;
  let rgb = [0, 1, 2].map((k) => Float32Array.from({ length: w * h }, (_, i) => d[4 * i + k] / 255));
  const mask = layout(glyphs, size, 32, 24, w, h);
  const put = (m, hex, by = 0) => channel(hex).forEach((v, k) => {
    for (let y = by; y < h; y++) for (let x = by; x < w; x++) {
      const a = m[(y - by) * w + x - by], i = y * w + x;
      if (a) rgb[k][i] += (v - rgb[k][i]) * a;
    }
  });
  if (look.shadow) put(mask, look.shadow, 2 * size);
  if (look.edge) put(dilate(mask, w, h), look.edge);
  put(mask, look.color);
  if (SIGNALS[look.signal]) rgb = degrade(rgb, w, h, SIGNALS[look.signal]);
  for (let i = 0; i < w * h; i++) for (let k = 0; k < 3; k++) d[4 * i + k] = rgb[k][i] * 255;
  g.putImageData(picture, 0, 0);
}
