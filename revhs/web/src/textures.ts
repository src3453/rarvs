// 画像を使わず、その場で描く材質。
import * as THREE from "three";
import { say } from "./words.ts";

export type Draw = (g: CanvasRenderingContext2D, w: number, h: number) => void;

export function canvas(w: number, h: number, draw: Draw): THREE.CanvasTexture {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  draw(c.getContext("2d")!, w, h);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  t.anisotropy = 8;
  return t;
}

/** 決まった種から同じ並びを返す乱数 */
export function random(seed: number): () => number {
  let s = seed >>> 0 || 1;
  return () => {
    s = (s + 0x6d2b79f5) | 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  return h >>> 0;
}

function pixels(w: number, h: number, f: (x: number, y: number) => [number, number, number]): THREE.CanvasTexture {
  return canvas(w, h, (g) => {
    const img = g.createImageData(w, h);
    for (let y = 0; y < h; y++)
      for (let x = 0; x < w; x++) {
        const [r, gg, b] = f(x, y);
        img.data.set([r, gg, b, 255], (y * w + x) * 4);
      }
    g.putImageData(img, 0, 0);
  });
}

/** つなぎ目のない滑らかな雑音 (0..1) */
function field(seed: number, cells: [number, number]): (u: number, v: number) => number {
  const r = random(seed);
  const [cx, cy] = cells;
  const g = Array.from({ length: cx * cy }, r);
  const s = (t: number) => t * t * (3 - 2 * t);
  return (u, v) => {
    const x = u * cx, y = v * cy;
    const ix = Math.floor(x), iy = Math.floor(y);
    const fx = s(x - ix), fy = s(y - iy);
    const at = (a: number, b: number) => g[(((b % cy) + cy) % cy) * cx + (((a % cx) + cx) % cx)];
    return (at(ix, iy) * (1 - fx) + at(ix + 1, iy) * fx) * (1 - fy) + (at(ix, iy + 1) * (1 - fx) + at(ix + 1, iy + 1) * fx) * fy;
  };
}

/** 木目。横方向に流れる */
export function wood(seed: number, dark: [number, number, number], light: [number, number, number]): THREE.CanvasTexture {
  const a = field(seed, [3, 14]), b = field(seed + 1, [6, 90]), c = field(seed + 2, [24, 256]);
  const t = pixels(1024, 512, (x, y) => {
    const u = x / 1024, v = y / 512;
    const ring = 0.5 + 0.5 * Math.sin((v * 9 + a(u, v) * 2.6) * Math.PI * 2);
    const k = Math.min(1, Math.max(0, 0.28 + 0.34 * ring * a(u, v) * 1.4 + 0.30 * b(u, v) + 0.20 * (c(u, v) - 0.5)));
    return [0, 1, 2].map((i) => dark[i] + (light[i] - dark[i]) * k) as [number, number, number];
  });
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  return t;
}

/** 織物調の壁紙 */
export function wallpaper(): THREE.CanvasTexture {
  const a = field(11, [5, 5]), b = field(12, [128, 40]), c = field(13, [40, 128]);
  const t = pixels(512, 512, (x, y) => {
    const u = x / 512, v = y / 512;
    const k = 0.84 + 0.10 * (a(u, v) - 0.5) + 0.12 * (b(u, v) - 0.5) + 0.12 * (c(u, v) - 0.5);
    return [148 * k, 143 * k, 122 * k];
  });
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  return t;
}

/** 樹脂の細かいしぼ (凹凸) */
export function grain(): THREE.CanvasTexture {
  const a = field(21, [128, 128]), b = field(22, [256, 256]);
  const t = pixels(512, 512, (x, y) => {
    const v = 255 * (0.5 * a(x / 512, y / 512) + 0.5 * b(x / 512, y / 512));
    return [v, v, v];
  });
  t.colorSpace = THREE.NoColorSpace;
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  return t;
}

/** スピーカーの布・パンチングの穴 */
export function mesh(): THREE.CanvasTexture {
  const t = canvas(64, 64, (g) => {
    g.fillStyle = "#1b1c1e";
    g.fillRect(0, 0, 64, 64);
    g.fillStyle = "#050506";
    for (const [x, y] of [[16, 16], [48, 48]]) {
      g.beginPath();
      g.arc(x, y, 10, 0, 7);
      g.fill();
    }
  });
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  return t;
}

/** ブラインド越しの月明かりの形 */
export function blinds(): THREE.CanvasTexture {
  return canvas(512, 512, (g) => {
    g.fillStyle = "#000";
    g.fillRect(0, 0, 512, 512);
    g.filter = "blur(3px)";
    g.fillStyle = "#fff";
    for (let i = 0; i < 13; i++) g.fillRect(96, 70 + i * 29, 320, 15);
    g.fillStyle = "#000";
    g.fillRect(250, 0, 12, 512);
  });
}

/** 手書きの字体。英語の字体にない文字 (日本語の題など) は、日本語の字体で書く */
export const HAND = say("", '"Covered By Your Grace", ') + '"851 Tegaki Zatsu", "Klee One", "Yu Gothic", cursive';
export const PRINT = '"Helvetica Neue", Arial, "Yu Gothic UI", "Hiragino Sans", sans-serif';

/** 描く前に、手書きの字体を読み込んでおく */
export async function fonts(text: string): Promise<void> {
  const wait = new Promise<void>((r) => setTimeout(r, 2500));
  const all = Promise.all([document.fonts.load(`48px ${HAND}`, text + "0123456789"), document.fonts.load('700 48px "DSEG7 Classic"', "0:")]);
  await Promise.race([all.then(() => {}, () => {}), wait]);
}

/**
 * 原点から下へ、縦書きにする。字の実際の高さに合わせて間を詰める。
 * `room` に収まらなければ `least` 倍まで小さくし、それでもだめなら末尾を省く。`middle` なら、原点を中央にする
 */
export function column(g: CanvasRenderingContext2D, text: string, size: number, room: number, least: number, middle = false): void {
  g.font = `${size}px ${HAND}`;
  g.textAlign = "center";
  g.textBaseline = "alphabetic";
  const cell = (c: string) => {
    const m = g.measureText(c);
    const tall = m.actualBoundingBoxAscent + m.actualBoundingBoxDescent;
    // 長音やかっこは寝かせる
    const lying = /[ー〜…‥「」『』（）()\-]/.test(c);
    const ink = lying ? m.actualBoundingBoxLeft + m.actualBoundingBoxRight : tall;
    // 「一」のように薄い字も、少しは場所を取る
    const step = /\s/.test(c) ? size * 0.35 : Math.max(ink, size * (/[、。]/.test(c) ? 0.25 : 0.42)) + size * 0.07;
    // 句読点と小さいかなは、右に寄せる
    const x = /[、。]/.test(c) ? size * 0.3 : /[ぁぃぅぇぉっゃゅょァィゥェォッャュョ]/.test(c) ? size * 0.1 : 0;
    return { c, lying, step, x, base: (m.actualBoundingBoxAscent - m.actualBoundingBoxDescent) / 2 };
  };
  const sum = (all: { step: number }[]) => all.reduce((s, i) => s + i.step, 0);
  let cells = [...text].map(cell);
  if (sum(cells) * least > room) {
    const end = cell("…");
    while (cells.length > 1 && (sum(cells) + end.step) * least > room) cells.pop();
    cells = [...cells, end];
  }
  const scale = Math.min(1, room / sum(cells));
  g.save();
  g.scale(scale, scale);
  let y = middle ? -sum(cells) / 2 : 0;
  for (const i of cells) {
    g.save();
    g.translate(i.x, y + i.step / 2);
    if (i.lying) g.rotate(Math.PI / 2);
    g.fillText(i.c, 0, i.base);
    g.restore();
    y += i.step;
  }
  g.restore();
}

/** `width` に収まるように文字を小さくして書く。収まらなければ末尾を省く */
export function fit(g: CanvasRenderingContext2D, text: string, x: number, y: number, width: number, size: number, font: string, least = 0.55): void {
  const set = (s: number) => (g.font = `${s}px ${font}`);
  set(size);
  let s = size;
  const w = g.measureText(text).width;
  if (w > width) s = Math.max(size * least, (size * width) / w);
  set(s);
  let t = text;
  while (t.length > 1 && g.measureText(t).width > width) t = t.slice(0, -2).trimEnd() + "…";
  g.fillText(t, x, y);
}
