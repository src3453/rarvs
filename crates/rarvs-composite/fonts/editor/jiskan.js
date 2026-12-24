// 下書きに使う 16×16 ドットの字形 jiskan16 (crates/rarvs-jtes/fonts)。JIS 第一・第二水準の漢字、かな、記号、全角の英数字がある
import { blank, HALF, HEIGHT } from "./font.js";

const WIDTH = 16;
/** 文字 → jiskan16.bin の中の位置 */
const places = new Map();
const euc = new TextDecoder("euc-jp");
for (let i = 0; i < 94 * 94; i++) {
  const char = euc.decode(Uint8Array.of(0xa1 + Math.floor(i / 94), 0xa1 + (i % 94)));
  if (char.length === 1 && char !== "\ufffd") places.set(char, i * 32);
}

export const isHalf = (char) => /[\x20-\x7e\u00a5｡-ﾟ]/.test(char);

/** 半角の字を、対応する全角の字にする */
function full(char) {
  if (char === " ") return "\u3000";
  if (/[!-~]/.test(char)) return String.fromCharCode(char.charCodeAt(0) + 0xfee0);
  return { "ﾞ": "゛", "ﾟ": "゜", "¥": "￥" }[char] ?? (isHalf(char) ? char.normalize("NFKC") : char);
}

/** 縦の画を 2 ドットの太さにする。1 ドットの縦線は、映像でにじんで薄くなる */
export const bold = (rows) => rows.map((r) => r.map((v, x) => v || (r[x - 1] ?? false)));

/** 字のある列だけを取り出し、`limit` 列に収まるまで、まとめても形の変わりにくい隣どうしをまとめる */
function squeeze(rows, limit) {
  const used = rows[0].flatMap((_, x) => (rows.some((r) => r[x]) ? [x] : []));
  if (!used.length) return [];
  const cols = Array.from({ length: used.at(-1) - used[0] + 1 }, (_, i) => rows.map((r) => r[used[0] + i]));
  while (cols.length > limit) {
    const loss = (i) => cols[i].filter((v, y) => v !== cols[i + 1][y]).length + Math.abs(i + 1 - cols.length / 2) / 100;
    let k = 0;
    for (let i = 1; i < cols.length - 1; i++) if (loss(i) < loss(k)) k = i;
    cols.splice(k, 2, cols[k].map((v, y) => v || cols[k + 1][y]));
  }
  return cols;
}

/** jiskan16 から下書きを作る。`w` を省くと、半角は 12 ドット、ほかは 16 ドット。字がなければ null */
export function draft(data, char, thick, w = isHalf(char) ? HALF : WIDTH) {
  const at = places.get(full(char));
  if (at === undefined) return null;
  let rows = Array.from({ length: HEIGHT }, (_, y) => Array.from({ length: WIDTH }, (_, x) => ((data[at + 2 * y + (x >> 3)] >> (7 - (x & 7))) & 1) === 1));
  if (thick) rows = bold(rows);
  if (w >= WIDTH) return { w, rows: rows.map((r) => Array.from({ length: w }, (_, x) => r[x] ?? false)) };
  // 字間を 1 ドット残す。句読点と濁点は左に寄せる
  const cols = squeeze(rows, Math.max(1, w - 1)), left = /[｡､ﾞﾟ]/.test(char) ? 1 : Math.floor((w - cols.length) / 2);
  const out = blank(w);
  cols.forEach((c, x) => c.forEach((v, y) => (out.rows[y][Math.max(0, left) + x] = v)));
  return out;
}
