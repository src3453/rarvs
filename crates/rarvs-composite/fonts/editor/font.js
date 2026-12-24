// フォントの原本の読み書きと、TTF の書き出し。エディタと serve.mjs の両方で使う。
//
// 1 字は { w, rows }。rows は上から HEIGHT 行で、各行は w 個の真偽。アイコンは私用領域の字で、name も持つ。
// RARVS の本体 (src/osd/dots.rs) も、同じ原本を読む。

/** 1 em のドット数と、そのうちベースラインより上の行数 */
export const HEIGHT = 16, ASCENT = 14;
/** 1 ドットの大きさ (1 em = 1024) */
const UNIT = 1024 / HEIGHT;
export const MAX_WIDTH = 64;
/** 半角の字の幅 */
export const HALF = 12;

/** アイコンに使う文字コード (私用領域) */
export const ICONS = [0xe000, 0xf8ff];
export const isIcon = (char) => char >= String.fromCodePoint(ICONS[0]) && char <= String.fromCodePoint(ICONS[1]);
/** アイコンの名前に使える字 */
export const ICON_NAME = /^[a-z0-9_-]+$/;

export const blank = (w) => ({ w, rows: Array.from({ length: HEIGHT }, () => Array(w).fill(false)) });
export const code = (char) => "U+" + char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0");

/** 原本を読む。{ name, credit, glyphs: Map<文字, 字形> }。アイコンの見出しは「U+E000 名前」 */
export function parse(text) {
  const font = { name: "", credit: "", glyphs: new Map() };
  let rows = null, char = "", icon = "";
  const close = (at) => {
    if (!rows) return;
    if (rows.length !== HEIGHT) throw new Error(`${at} 行目: ${code(char)} が ${HEIGHT} 行ではありません`);
    font.glyphs.set(char, { w: rows[0].length, rows, ...(icon && { name: icon }) });
    rows = null;
  };
  const lines = text.split(/\r?\n/);
  lines.forEach((line, i) => {
    const head = /^U\+([0-9A-F]{4,6}) (.*)$/.exec(line), key = /^(name|credit): (.*)$/.exec(line);
    if (head) {
      close(i);
      const n = parseInt(head[1], 16);
      if (n > 0xffff) throw new Error(`${i + 1} 行目: U+FFFF より後ろの字は使えません`);
      char = String.fromCodePoint(n);
      if (font.glyphs.has(char)) throw new Error(`${i + 1} 行目: ${code(char)} が 2 つあります`);
      icon = isIcon(char) ? head[2] : "";
      if (isIcon(char) && (!ICON_NAME.test(icon) || [...font.glyphs.values()].some((g) => g.name === icon))) throw new Error(`${i + 1} 行目: アイコンの名前が使えません: ${icon}`);
      rows = [];
    } else if (/^[.#]+$/.test(line) && rows) {
      if (line.length > MAX_WIDTH || (rows.length && rows[0].length !== line.length)) throw new Error(`${i + 1} 行目: 幅が合いません`);
      rows.push([...line].map((c) => c === "#"));
    } else if (key && !rows) font[key[1]] = key[2].trim();
    else if (line.trim() && !line.startsWith("//")) throw new Error(`${i + 1} 行目を読めません: ${line}`);
  });
  close(lines.length);
  if (!font.name) throw new Error("name がありません");
  if (!font.glyphs.size) throw new Error("字がありません");
  return font;
}

/** 原本の形に書く。字は文字コード順 */
export function format(font) {
  const out = ["// RARVS の画面の文字とアイコンの原本。直すときは editor/serve.mjs を使う", `name: ${font.name}`, `credit: ${font.credit}`, ""];
  for (const [char, g] of [...font.glyphs].sort((a, b) => a[0].codePointAt(0) - b[0].codePointAt(0))) {
    out.push(`${code(char)} ${g.name ?? char}`, ...g.rows.map((r) => r.map((v) => (v ? "#" : ".")).join("")), "");
  }
  return out.join("\n");
}

/** 格子の縁をたどって輪郭にする。点は左上が原点で、下が正。塗る側が進む向きの右 */
function outline(grid) {
  const at = (x, y) => grid[y]?.[x] ?? false, next = new Map();
  const edge = (x0, y0, x1, y1) => {
    const k = `${x0},${y0}`;
    next.set(k, [...(next.get(k) ?? []), [x1, y1]]);
  };
  grid.forEach((row, y) => row.forEach((on, x) => {
    if (!on) return;
    if (!at(x, y - 1)) edge(x, y, x + 1, y);
    if (!at(x + 1, y)) edge(x + 1, y, x + 1, y + 1);
    if (!at(x, y + 1)) edge(x + 1, y + 1, x, y + 1);
    if (!at(x - 1, y)) edge(x, y + 1, x, y);
  }));
  const loops = [];
  while (next.size) {
    const first = next.keys().next().value.split(",").map(Number), points = [];
    let p = first, dir = [0, 0];
    do {
      const k = `${p}`, ways = next.get(k);
      // 角だけで触れるところでは右に曲がり、別々の輪郭にする
      const turn = ([x, y]) => dir[0] * (y - p[1]) - dir[1] * (x - p[0]);
      const i = ways.reduce((best, way, j) => (turn(way) > turn(ways[best]) ? j : best), 0);
      const [to] = ways.splice(i, 1);
      if (!ways.length) next.delete(k);
      const step = [to[0] - p[0], to[1] - p[1]];
      if (step[0] !== dir[0] || step[1] !== dir[1]) points.push(p);
      [p, dir] = [to, step];
    } while (p[0] !== first[0] || p[1] !== first[1]);
    loops.push(points);
  }
  return loops;
}

const u16 = (v) => [(v >> 8) & 255, v & 255];
const u32 = (v) => [(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255];
const words = (...v) => v.flatMap(u16);
const padded = (b) => [...b, ...Array(-b.length & 3).fill(0)];

function glyf(grid) {
  const loops = outline(grid).map((l) => l.map(([x, y]) => [x * UNIT, (ASCENT - y) * UNIT]));
  if (!loops.length) return { bytes: [], box: null, points: 0, contours: 0 };
  const all = loops.flat(), xs = all.map((p) => p[0]), ys = all.map((p) => p[1]);
  const box = [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
  let end = -1;
  const ends = loops.map((l) => (end += l.length));
  const steps = (i) => all.flatMap((p, k) => u16(p[i] - (k ? all[k - 1][i] : 0)));
  // 座標はどれも 2 バイトの差で書く
  const bytes = [...words(loops.length, ...box, ...ends, 0), ...all.map(() => 1), ...steps(0), ...steps(1)];
  return { bytes: padded(bytes), box, points: all.length, contours: loops.length };
}

const sum = (b) => {
  let s = 0;
  for (let i = 0; i < b.length; i += 4) s = (s + ((b[i] << 24) | (b[i + 1] << 16) | (b[i + 2] << 8) | b[i + 3])) >>> 0;
  return s;
};

/** TTF を作る。ドットの形をそのまま輪郭にする */
export function ttf(font) {
  const chars = [...font.glyphs.keys()].sort((a, b) => a.codePointAt(0) - b.codePointAt(0));
  const box = blank(HALF);
  for (let y = 0; y < 14; y++) for (let x = 0; x < 10; x++) box.rows[y][x] = y < 2 || y > 11 || x < 2 || x > 7;
  // 先頭は、字がないときの箱
  const glyphs = [box, ...chars.map((c) => font.glyphs.get(c))];
  const shapes = glyphs.map((g) => glyf(g.rows));
  const boxes = shapes.flatMap((s) => (s.box ? [s.box] : []));
  const edge = (i, pick) => pick(...boxes.map((b) => b[i]));
  const bounds = [edge(0, Math.min), edge(1, Math.min), edge(2, Math.max), edge(3, Math.max)];
  const widths = glyphs.map((g) => g.w * UNIT), ascent = ASCENT * UNIT, descent = ascent - 1024;
  const first = chars[0].codePointAt(0), last = chars.at(-1).codePointAt(0);

  const offsets = [0];
  shapes.forEach((s) => offsets.push(offsets.at(-1) + s.bytes.length));

  // 続いている文字コードをまとめる
  const runs = [];
  chars.forEach((c, i) => {
    const n = c.codePointAt(0), r = runs.at(-1);
    if (r && r.end + 1 === n) r.end = n;
    else runs.push({ start: n, end: n, glyph: i + 1 });
  });
  if (runs.at(-1).end !== 0xffff) runs.push({ start: 0xffff, end: 0xffff, glyph: 0 });
  const n = runs.length, log = Math.floor(Math.log2(n));
  const map = words(4, 16 + 8 * n, 0, 2 * n, 2 << log, log, 2 * n - (2 << log), ...runs.map((r) => r.end), 0, ...runs.map((r) => r.start), ...runs.map((r) => r.glyph - r.start), ...runs.map(() => 0));

  // ソフトが見分けるための名前。RARVS OSD なら rarvs_osd
  const id = font.name.toLowerCase().replace(/[^a-z0-9]+/g, "_");
  const texts = [[0, font.credit], [1, font.name], [2, "Regular"], [3, id], [4, font.name], [5, "Version 1.0"], [6, id]];
  let at = 0;
  const strings = texts.map(([, t]) => [...t].flatMap((c) => u16(c.charCodeAt(0))));
  const records = texts.flatMap(([kind], i) => {
    const r = words(3, 1, 0x409, kind, strings[i].length, at);
    at += strings[i].length;
    return r;
  });

  const tables = {
    "OS/2": [
      ...words(4, Math.round(widths.reduce((a, b) => a + b) / widths.length), 400, 5, 0, 512, 512, 0, 0, 512, 512, 0, 256, 64, 320, 0),
      ...[2, 0, 5, 9, 0, 0, 0, 0, 0, 0], ...u32(1 | (1 << 17)), ...u32(0), ...u32(0), ...u32(0), ...[..."RVS "].map((c) => c.charCodeAt(0)),
      ...words(0x40, first, last, ascent, descent, 0, ascent, -descent), ...u32(1), ...u32(0), ...words(10 * UNIT, ascent, 0, 32, 1),
    ],
    cmap: [...words(0, 1, 3, 1), ...u32(12), ...map],
    // 小さな字でも、縁をぼかさずに描く
    gasp: words(0, 1, 0xffff, 2),
    glyf: shapes.flatMap((s) => s.bytes),
    head: [...u32(0x10000), ...u32(0x10000), ...u32(0), ...u32(0x5f0f3cf5), ...words(0b1011, 1024), ...Array(16).fill(0), ...words(...bounds, 0, 8, 2, 1, 0)],
    hhea: [...u32(0x10000), ...words(ascent, descent, 0, Math.max(...widths), bounds[0], 0, bounds[2], 1, 0, 0, 0, 0, 0, 0, 0, glyphs.length)],
    hmtx: glyphs.flatMap((_, i) => words(widths[i], shapes[i].box?.[0] ?? 0)),
    loca: offsets.flatMap(u32),
    maxp: [...u32(0x10000), ...words(glyphs.length, Math.max(...shapes.map((s) => s.points)), Math.max(...shapes.map((s) => s.contours)), 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0)],
    name: [...words(0, texts.length, 6 + 12 * texts.length), ...records, ...strings.flat()],
    post: [...u32(0x30000), ...u32(0), ...words(-64, 64), ...Array(20).fill(0)],
  };
  const tags = Object.keys(tables).sort(), power = Math.floor(Math.log2(tags.length));
  const out = [...u32(0x10000), ...words(tags.length, 16 << power, power, 16 * tags.length - (16 << power))], body = [];
  let head = 0;
  for (const tag of tags) {
    const data = padded(tables[tag]), offset = 12 + 16 * tags.length + body.length;
    if (tag === "head") head = offset;
    out.push(...[...tag].map((c) => c.charCodeAt(0)), ...u32(sum(data)), ...u32(offset), ...u32(tables[tag].length));
    for (const b of data) body.push(b);
  }
  const bytes = Uint8Array.from([...out, ...body]);
  bytes.set(u32((0xb1b0afba - sum(bytes)) >>> 0), head + 8);
  return bytes;
}
