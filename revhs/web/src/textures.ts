// その場で描く材質と、樹脂のしぼ。
import * as THREE from "three";
import plasticNormal from "./assets/textures/plastic-normal.jpg?url&no-inline";
import plasticRoughness from "./assets/textures/plastic-roughness.jpg?url&no-inline";
import { jis, loadJis, stamp } from "./jis.ts";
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

/** 樹脂のしぼ。色は材質ごとに違うので、凹凸と粗さだけを持つ */
export interface Grain {
  normal: THREE.Texture;
  rough: THREE.Texture;
}

/** 粗さの画像の平均。材質の粗さは、これで割っておく */
export const GRAIN_ROUGH = 0.8;

export async function grain(): Promise<Grain> {
  const load = async (url: string) => {
    const t = await new THREE.TextureLoader().loadAsync(url);
    // glTF の UV に合わせる
    t.flipY = false;
    t.wrapS = t.wrapT = THREE.RepeatWrapping;
    t.anisotropy = 8;
    return t;
  };
  const [normal, rough] = await Promise.all([load(plasticNormal), load(plasticRoughness)]);
  return { normal, rough };
}

/** ブラインド越しの光の形 */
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
/** テレビの画面の文字。デッキの画面の文字と同じ、RARVS の書体 */
export const OSD = '"RARVS OSD"';
export const PRINT = '"Helvetica Neue", Arial, "Yu Gothic UI", "Hiragino Sans", sans-serif';

/** テレビの画面で、jiskan16 の字形を使う字 (全角のかな、漢字、記号) */
const wide = (char: string) => (/^[\u3000-\u9fff\uff01-\uff60]$/.test(char) ? jis(char) : undefined);

/**
 * テレビの画面の 1 行を、左上を `x`、`y` に合わせて描く。かなと漢字は jiskan16、ほかは RARVS のドットフォント。
 * `size` は 1 字の高さで、うち上の 7/8 がベースラインより上。幅は字ごとに違う。`tall` は縦の倍率、`gap` は字間に足すドット数
 */
export function dots(g: CanvasRenderingContext2D, text: string, x: number, y: number, size: number, { align = "left", tall = 1, gap = 0 }: { align?: "left" | "right"; tall?: number; gap?: number } = {}): void {
  const dot = size / 16;
  g.save();
  g.font = `${size}px ${OSD}`;
  g.textAlign = "left";
  const cells = [...text].map((char) => {
    const glyph = wide(char);
    return { char, glyph, width: (glyph ? size : g.measureText(char).width) + gap * dot };
  });
  const total = cells.reduce((a, c) => a + c.width, -gap * dot);
  g.translate(align === "right" ? x - total : x, y);
  g.scale(1, tall);
  let at = 0;
  for (const { char, glyph, width } of cells) {
    if (glyph) stamp(g, glyph, at, 0, dot);
    else g.fillText(char, at, (size * 7) / 8);
    at += width;
  }
  g.restore();
}

/** 描く前に、手書きの字体と、画面や液晶の字を読み込んでおく */
export async function fonts(text: string): Promise<void> {
  const wait = new Promise<void>((r) => setTimeout(r, 2500));
  const all = Promise.all([document.fonts.load(`48px ${HAND}`, text + "0123456789"), document.fonts.load('italic 700 48px "DSEG7 Classic"', "0:"), document.fonts.load(`32px ${OSD}`, "Aｱ"), loadJis()]);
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
