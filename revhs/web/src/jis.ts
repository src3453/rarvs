// 漢字 ROM の字形。全角は jiskan16 (16×16 ドット)、半角は 8x16rk (8×16 ドット)。
// OS のフォントを使わないので、どの環境でも同じ形になる。
import full from "../../../crates/rarvs-jtes/fonts/jiskan16.bin?url";
import half from "../../../crates/rarvs-osd/fonts/8x16rk.bin?url";

/** 1 字の高さ [ドット] */
export const HEIGHT = 16;

export interface Glyph {
  /** 幅 [ドット] */
  w: number;
  /** 上の行から順に、1 行 `w` ビット。最上位ビットが左 */
  rows: Uint8Array;
}

const glyphs = new Map<string, Glyph>();

export async function loadJis(): Promise<void> {
  if (glyphs.size) return;
  const [wide, narrow] = await Promise.all([full, half].map(async (url) => new Uint8Array(await (await fetch(url)).arrayBuffer())));
  const add = (char: string, rows: Uint8Array) => {
    // 字形のない位置は、すべて 0
    if (/\s/.test(char) || rows.some((r) => r)) glyphs.set(char, { w: rows.length / 2, rows });
  };
  // 区点の順に 1 字 32 バイト
  const euc = new TextDecoder("euc-jp");
  for (let i = 0; i < 94 * 94; i++) {
    const char = euc.decode(Uint8Array.of(0xa1 + Math.floor(i / 94), 0xa1 + (i % 94)));
    if (char.length === 1 && char !== "\ufffd") add(char, wide.subarray(i * 32, i * 32 + 32));
  }
  // JIS X 0201 の 0x20 から順に 1 字 16 バイト。0x5C は円記号
  const roman = (code: number) => narrow.subarray((code - 0x20) * 16, (code - 0x1f) * 16);
  for (let c = 0x20; c < 0x7f; c++) add(c === 0x5c ? "¥" : String.fromCharCode(c), roman(c));
  for (let c = 0xa1; c < 0xe0; c++) add(String.fromCharCode(0xff61 + c - 0xa1), roman(c));
}

/** JIS の字に、Unicode の別の符号が当てられているもの */
const SAME: Record<string, string> = { "〜": "～", "−": "－", "‖": "∥", "—": "―", "–": "-", "\\": "＼" };

/** 字形。漢字 ROM にない字は undefined */
export const jis = (char: string): Glyph | undefined => glyphs.get(SAME[char] ?? char);

/** 1 行を字形の並びにする。ない字は近い字に置きかえ、それもなければ `〓` にする */
export function typeset(text: string): Glyph[] {
  const near = (char: string): string[] => {
    // ① → 1、é → e、™ → TM
    const plain = [...char.normalize("NFKC").normalize("NFD").replace(/\p{M}/gu, "")];
    return plain.length && plain.every(jis) ? plain : ["〓"];
  };
  // 絵文字に付く、見えない字は除く
  const shown = [...text.normalize("NFC").replace(/[\p{Cf}\p{Cc}\ufe00-\ufe0f]/gu, "")];
  return shown.flatMap((c) => (jis(c) ? [c] : near(c))).flatMap((c) => jis(c) ?? []);
}

export const width = (line: Glyph[]): number => line.reduce((a, g) => a + g.w, 0);

/** 左上を `x`、`y` に合わせて、1 ドットを `dot` の大きさで描く */
export function stamp(g: CanvasRenderingContext2D, glyph: Glyph, x: number, y: number, dot = 1): void {
  const { w, rows } = glyph;
  for (let i = 0; i < w * HEIGHT; i++) if (rows[i >> 3] & (0x80 >> (i & 7))) g.fillRect(x + (i % w) * dot, y + Math.floor(i / w) * dot, dot, dot);
}
