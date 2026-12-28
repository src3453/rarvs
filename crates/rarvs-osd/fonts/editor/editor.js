import { blank, code, format, HALF, HEIGHT, ICON_NAME, ICONS, isIcon, MAX_WIDTH, parse } from "./font.js";
import { draft, isHalf } from "./jiskan.js";
import { render } from "./preview.js";

const $ = (id) => document.getElementById(id);
const VIDEO = "#0f17b4", DOT = "#fff", GUIDE = "#ffd84a";

let font, char, saved, etag, jiskan, clip = null, undo = [], redo = [], tool = "pen", image = null;
/** 選んだ範囲 { x, y, w, h } と、そこから浮かせた絵 { rows, base }。base は、浮かせた絵を除いた字の全体 */
let area = null, float = null;
const glyph = () => font.glyphs.get(char);
const sorted = () => [...font.glyphs.keys()].sort((a, b) => a.codePointAt(0) - b.codePointAt(0));
const label = (c) => (isIcon(c) ? font.glyphs.get(c).name : c === " " ? "空白" : c);

/** キャンバスを、画面の画素に合わせた大きさにする */
function sheet(canvas, w, h) {
  const r = devicePixelRatio;
  canvas.width = Math.round(w * r);
  canvas.height = Math.round(h * r);
  canvas.style.width = `${w}px`;
  canvas.style.height = `${h}px`;
  const g = canvas.getContext("2d");
  g.scale(r, r);
  return g;
}

const draw = (g, rows, dot) => rows.forEach((r, y) => r.forEach((on, x) => on && g.fillRect(x * dot, y * dot, dot, dot)));

// ── サイズガイド ──────────────────────────────

/** 字の種類ごとに、いちばん多い端の位置を返す。`side` は 0 = 上、1 = 下、2 = 左、3 = 右の余り */
function common(chars, side) {
  const count = new Map();
  for (const c of chars) {
    const g = font.glyphs.get(c);
    const ys = g?.rows.flatMap((r, y) => (r.some(Boolean) ? [y] : []));
    if (!ys?.length) continue;
    const xs = g.rows.flatMap((r) => r.flatMap((v, x) => (v ? [x] : [])));
    const at = [ys[0], ys.at(-1) + 1, Math.min(...xs), g.w - 1 - Math.max(...xs)][side];
    count.set(at, (count.get(at) ?? 0) + 1);
  }
  return [...count].sort((a, b) => b[1] - a[1])[0]?.[0];
}

const CAPS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ", KANA = "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ";
/** 今ある字から割り出した線。高さは [行, 名前] で、同じ高さの名前はまとめる */
function measure() {
  const lines = new Map();
  for (const [name, chars, side] of [["大文字の上", CAPS, 0], ["カナの上", KANA, 0], ["小文字の上", "acemnorsuvwxz", 0], ["ベースライン", CAPS, 1], ["カナの下", KANA, 1]]) {
    const y = common(chars, side);
    if (y !== undefined) lines.set(y, [...(lines.get(y) ?? []), name]);
  }
  return { lines, left: common(CAPS, 2) ?? 0, gap: common(CAPS, 3) ?? 0 };
}
let guide;

// ── 表示 ──────────────────────────────────

const TOP = 10, cell = () => Math.min(22, Math.floor(820 / glyph().w));

function drawGrid(rows = glyph().rows) {
  const one = glyph(), c = cell(), w = one.w * c, h = HEIGHT * c, g = sheet($("grid"), w + 180, h + 2 * TOP);
  g.translate(0, TOP);
  g.fillStyle = VIDEO;
  g.fillRect(0, 0, w, h);
  g.fillStyle = DOT;
  draw(g, rows, c);
  // 4 ドットごとに濃くする
  for (let x = 1; x < one.w; x++) {
    g.fillStyle = x % 4 ? "#7f8cff55" : "#7f8cffcc";
    g.fillRect(x * c, 0, 1, h);
  }
  for (let y = 1; y < HEIGHT; y++) {
    g.fillStyle = y % 4 ? "#7f8cff55" : "#7f8cffcc";
    g.fillRect(0, y * c, w, 1);
  }
  // 白いドットの上でも見えるように、暗い縁を付ける
  const line = (...points) => {
    for (const [style, width] of [["#0009", 4], [GUIDE, 2]]) {
      g.strokeStyle = style;
      g.lineWidth = width;
      g.beginPath();
      points.forEach(([x, y]) => g.lineTo(x, y));
      g.stroke();
    }
  };
  for (const x of [guide.left, one.w - guide.gap]) if (x > 0 && x < one.w) line([x * c, 0], [x * c, h]);
  g.font = `13px ${getComputedStyle(document.body).fontFamily}`;
  g.textBaseline = "middle";
  for (const [y, names] of guide.lines) {
    line([0, y * c], [w + 10, y * c]);
    g.fillStyle = GUIDE;
    g.fillText(names.join("・"), w + 16, y * c);
  }
  if (area) {
    g.setLineDash([5, 4]);
    for (const [style, shift] of [["#000", 0], ["#fff", 5]]) {
      g.strokeStyle = style;
      g.lineWidth = 2;
      g.lineDashOffset = shift;
      g.strokeRect(area.x * c, area.y * c, area.w * c, area.h * c);
    }
  }
}

function thumb(c) {
  const one = font.glyphs.get(c), g = sheet(entry(c).firstChild, one.w * 2, HEIGHT * 2);
  g.fillStyle = DOT;
  draw(g, one.rows, 2);
}

const entry = (c) => [...$("icons").children, ...$("chars").children].find((b) => b.dataset.char === c);
function drawList() {
  const make = (c) => {
    const b = document.createElement("button");
    b.append(document.createElement("canvas"));
    b.title = isIcon(c) ? label(c) : `${label(c)} ${code(c)}`;
    b.ariaLabel = b.title;
    b.dataset.char = c;
    b.onclick = () => select(c);
    return b;
  };
  const all = sorted();
  $("icons").replaceChildren(...all.filter(isIcon).map(make));
  $("chars").replaceChildren(...all.filter((c) => !isIcon(c)).map(make));
  all.forEach(thumb);
}

/** 見本の文を字に分ける。アイコンは RARVS の書き方と同じ {icon:名前} */
function split(text) {
  const icons = new Map([...font.glyphs].flatMap(([c, g]) => (g.name ? [[g.name, c]] : [])));
  return [...text.replace(/\{icon:([a-z0-9_-]+)\}/g, (all, name) => icons.get(name) ?? all)];
}

function drawPreview() {
  const text = split($("text").value), on = (id) => ($(`${id}On`).checked ? $(id).value : null);
  render($("preview"), text.map((c) => font.glyphs.get(c) ?? blank(isHalf(c) ? HALF : 16)), {
    color: $("color").value, edge: on("edge"), shadow: on("shadow"), size: +$("size").value, back: $("back").value, image, signal: $("signal").value,
  });
  const lost = [...new Set(text.filter((c) => !font.glyphs.has(c)))];
  $("missing").replaceChildren(...(lost.length ? ["まだない字:"] : []), ...lost.map((c) => {
    const b = document.createElement("button");
    b.textContent = `${c} を追加`;
    b.onclick = () => add([c]);
    return b;
  }));
}

function update() {
  const one = glyph(), icon = isIcon(char);
  guide = measure();
  $("name").textContent = font.name;
  $("char").textContent = label(char);
  $("code").textContent = icon ? `{icon:${one.name}}` : code(char);
  $("width").value = one.w;
  $("drafts").hidden = icon || !draft(jiskan, char, false);
  $("undo").disabled = !undo.length;
  $("redo").disabled = !redo.length;
  $("paste").disabled = !clip;
  $("remove").disabled = font.glyphs.size === 1;
  $("save").disabled = format(font) === saved;
  for (const b of document.querySelectorAll("[data-tool]")) b.setAttribute("aria-pressed", b.dataset.tool === tool);
  drawGrid();
  drawPreview();
}

function select(c) {
  document.querySelector("#lists [aria-current]")?.removeAttribute("aria-current");
  area = float = null;
  char = c;
  const b = entry(c);
  b.setAttribute("aria-current", "true");
  b.scrollIntoView({ block: "nearest" });
  update();
}

// ── 編集 ──────────────────────────────────

const snapshot = () => ({ text: format(font), char });

/** 直前の状態を残してから変える */
function remember() {
  undo.push(snapshot());
  redo = [];
  say("");
}

function change(edit) {
  remember();
  edit(glyph());
  thumb(char);
  update();
}

function restore(from, to) {
  if (!from.length) return;
  to.push(snapshot());
  const past = from.pop();
  font = parse(past.text);
  drawList();
  select(font.glyphs.has(char) ? char : past.char);
}

function add(chars) {
  const fresh = [...new Set(chars)].filter((c) => !font.glyphs.has(c) && c.trim() && c.length === 1 && !isIcon(c));
  if (fresh.length) {
    remember();
    for (const c of fresh) font.glyphs.set(c, draft(jiskan, c, true) ?? blank(isHalf(c) ? HALF : 16));
    drawList();
    show(fresh.join(""));
  }
  const first = fresh[0] ?? chars.find((c) => font.glyphs.has(c));
  if (first) select(first);
}

/** 足した字が見えるように、見本の文に加える */
function show(text) {
  if (!$("text").value.includes(text)) $("text").value += text;
}

function addIcon(name) {
  const old = [...font.glyphs].find(([, g]) => g.name === name);
  if (old) return select(old[0]);
  let n = ICONS[0];
  while (font.glyphs.has(String.fromCodePoint(n))) n++;
  if (n > ICONS[1] || !ICON_NAME.test(name)) return;
  remember();
  font.glyphs.set(String.fromCodePoint(n), { ...blank(24), name });
  drawList();
  show(`{icon:${name}}`);
  select(String.fromCodePoint(n));
}

const setWidth = (one, w) => {
  one.rows = one.rows.map((r) => Array.from({ length: w }, (_, x) => r[x] ?? false));
  one.w = w;
};

const inside = (x, y, r) => r && x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h;
const cut = (rows, r) => Array.from({ length: r.h }, (_, y) => Array.from({ length: r.w }, (_, x) => rows[r.y + y]?.[r.x + x] ?? false));
/** 選んだ範囲 (なければ全体) を書き換える */
const alter = (f) => change((one) => {
  const r = area ?? { x: 0, y: 0, w: one.w, h: HEIGHT }, part = f(cut(one.rows, r));
  one.rows = one.rows.map((row, y) => row.map((v, x) => (inside(x, y, r) ? part[y - r.y][x - r.x] : v)));
  float = null;
});

/** 2 点を結ぶドット */
function between(a, b) {
  const n = Math.max(Math.abs(b.x - a.x), Math.abs(b.y - a.y), 1);
  return Array.from({ length: n + 1 }, (_, i) => [Math.round(a.x + ((b.x - a.x) * i) / n), Math.round(a.y + ((b.y - a.y) * i) / n)]);
}
const span = (a, b) => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x) + 1, h: Math.abs(a.y - b.y) + 1 });

function plot(rows, points, on) {
  for (const [x, y] of points) if (rows[y]?.[x] !== undefined) rows[y][x] = on;
  return rows;
}

/** 押したところとつながっている、同じ色のドット */
function flood(rows, { x, y }) {
  const on = rows[y][x], seen = new Set(), todo = [[x, y]];
  while (todo.length) {
    const [px, py] = todo.pop(), key = py * MAX_WIDTH + px;
    if (rows[py]?.[px] !== on || seen.has(key)) continue;
    seen.add(key);
    todo.push([px + 1, py], [px - 1, py], [px, py + 1], [px, py - 1]);
  }
  return [...seen].map((k) => [k % MAX_WIDTH, Math.floor(k / MAX_WIDTH)]);
}

/** 浮かせた絵を、今の位置に重ねる */
function settle(one) {
  one.rows = float.base.map((r, y) => r.map((v, x) => v || (float.rows[y - area.y]?.[x - area.x] ?? false)));
}

/** ドラッグ中の操作。from は押したドット、last は直前のドット */
let drag = null;
const spot = (e) => {
  const box = $("grid").getBoundingClientRect(), c = cell();
  return { x: Math.floor((e.clientX - box.left) / c), y: Math.floor((e.clientY - box.top - TOP) / c) };
};
const clamp = (p) => ({ x: Math.min(glyph().w - 1, Math.max(0, p.x)), y: Math.min(HEIGHT - 1, Math.max(0, p.y)) });

$("grid").onpointerdown = (e) => {
  const p = spot(e), one = glyph();
  if (e.button !== 0 || one.rows[p.y]?.[p.x] === undefined) return;
  $("grid").setPointerCapture(e.pointerId);
  if (tool === "select") {
    if (inside(p.x, p.y, area)) {
      remember();
      if (!float) float = { rows: cut(one.rows, area), base: one.rows.map((r, y) => r.map((v, x) => v && !inside(x, y, area))) };
      drag = { move: true, from: p, at: { ...area } };
    } else {
      float = null;
      area = null;
      drag = { from: p };
      drawGrid();
    }
    return;
  }
  area = float = null;
  const on = !one.rows[p.y][p.x];
  if (tool === "fill") return change((g) => plot(g.rows, flood(g.rows, p), on));
  remember();
  drag = { from: p, last: p, on, base: structuredClone(one.rows) };
  moved(p);
};

function moved(p) {
  const one = glyph();
  if (drag.move) {
    area = { ...area, x: drag.at.x + p.x - drag.from.x, y: drag.at.y + p.y - drag.from.y };
    settle(one);
  } else if (tool === "select") {
    area = span(drag.from, clamp(p));
    return drawGrid();
  } else if (tool === "pen") {
    // 速く動かしても途切れないように、直前のドットからの間も塗る
    plot(one.rows, between(drag.last, p), drag.on);
    drag.last = p;
  } else {
    const r = span(drag.from, clamp(p));
    const points = tool === "line" ? between(drag.from, clamp(p)) : [];
    if (tool === "box") for (let y = r.y; y < r.y + r.h; y++) for (let x = r.x; x < r.x + r.w; x++) if (x === r.x || y === r.y || x === r.x + r.w - 1 || y === r.y + r.h - 1) points.push([x, y]);
    one.rows = plot(structuredClone(drag.base), points, drag.on);
  }
  thumb(char);
  update();
}
$("grid").onpointermove = (e) => drag && moved(spot(e));
$("grid").onpointerup = $("grid").onpointercancel = () => (drag = null);

function pick(name) {
  tool = name;
  area = float = null;
  update();
}
for (const b of document.querySelectorAll("[data-tool]")) b.onclick = () => pick(b.dataset.tool);

$("width").onchange = (e) => {
  const w = Math.min(MAX_WIDTH, Math.max(1, Math.round(+e.target.value) || glyph().w));
  area = float = null;
  if (w === glyph().w) update();
  else change((one) => setWidth(one, w));
};
for (const b of document.querySelectorAll("[data-move]")) {
  const [dx, dy] = b.dataset.move.split(",").map(Number);
  b.onclick = () => alter((rows) => rows.map((r, y) => r.map((_, x) => rows[y - dy]?.[x - dx] ?? false)));
}
$("flipX").onclick = () => alter((rows) => rows.map((r) => r.toReversed()));
$("flipY").onclick = () => alter((rows) => rows.toReversed());
$("invert").onclick = () => alter((rows) => rows.map((r) => r.map((v) => !v)));
$("clear").onclick = () => alter((rows) => rows.map((r) => r.map(() => false)));
for (const [id, thick] of [["thin", false], ["thick", true]]) $(id).onclick = () => change((one) => (one.rows = draft(jiskan, char, thick, one.w).rows));

const copy = () => {
  clip = cut(glyph().rows, area ?? { x: 0, y: 0, w: glyph().w, h: HEIGHT });
  update();
};
/** 貼り付けた絵は浮いていて、重ねる位置をドラッグで決められる */
const paste = () => clip && change((one) => {
  if (!one.rows.flat().some(Boolean) && clip.length === HEIGHT && !isIcon(char)) setWidth(one, clip[0].length);
  tool = "select";
  float = { rows: structuredClone(clip), base: structuredClone(one.rows) };
  area = { x: 0, y: 0, w: clip[0].length, h: clip.length };
  settle(one);
});
$("copy").onclick = copy;
$("paste").onclick = paste;
$("remove").onclick = () => {
  remember();
  const all = sorted(), i = all.indexOf(char);
  font.glyphs.delete(char);
  drawList();
  select(all[i + 1] ?? all[i - 1]);
};
$("undo").onclick = () => restore(undo, redo);
$("redo").onclick = () => restore(redo, undo);
for (const [id, run] of [["add", (v) => add([...v])], ["addIcon", addIcon]]) $(id).onsubmit = (e) => {
  e.preventDefault();
  const input = e.target.querySelector("input");
  run(input.value);
  input.value = "";
};

// ── 映像の見え方 ───────────────────────────────

const LOOKS = ["text", "color", "edgeOn", "edge", "shadowOn", "shadow", "size", "back", "signal"];
try {
  for (const [id, v] of Object.entries(JSON.parse(localStorage.look ?? "{}"))) $(id)[typeof v === "boolean" ? "checked" : "value"] = v;
} catch {
  // 読めない設定は使わない
}
for (const id of LOOKS) $(id).addEventListener("input", () => {
  $("file").hidden = $("back").value !== "image";
  localStorage.look = JSON.stringify(Object.fromEntries(LOOKS.filter((k) => k !== "back" || $("back").value !== "image").map((k) => [k, $(k).type === "checkbox" ? $(k).checked : $(k).value])));
  drawPreview();
});
$("file").onchange = async (e) => {
  try {
    image = e.target.files[0] ? await createImageBitmap(e.target.files[0]) : null;
  } catch {
    image = null;
    say("この画像は開けません");
  }
  drawPreview();
};

// ── 読み書き ────────────────────────────────

function say(text, stale = false) {
  $("status").textContent = text;
  $("reload").hidden = !stale;
}

async function load() {
  jiskan ??= new Uint8Array(await (await fetch("/jiskan16.bin")).arrayBuffer());
  const res = await fetch("/font"), text = await res.text();
  if (!res.ok) return say(text);
  try {
    font = parse(text);
  } catch (e) {
    return say(`原本を読めません。${e.message}`);
  }
  etag = res.headers.get("ETag");
  saved = format(font);
  undo = [];
  redo = [];
  say("");
  drawList();
  select(font.glyphs.has(char) ? char : font.glyphs.has("A") ? "A" : sorted()[0]);
}

async function save() {
  const text = format(font);
  if (text === saved) return;
  $("save").disabled = true;
  try {
    const res = await fetch("/font", { method: "PUT", body: text, headers: { "If-Match": etag } });
    if (res.ok) {
      etag = res.headers.get("ETag");
      saved = text;
      say("保存しました。次のビルドから画面に出ます");
    } else if (res.status === 409) say("ほかで原本が書き換えられています。読み直すと、ここでの変更は消えます", true);
    else say(`保存できません。${await res.text()}`);
  } catch {
    say("保存できません。serve.mjs が動いているか確かめてください");
  }
  $("save").disabled = format(font) === saved;
}
$("save").onclick = save;
$("reload").onclick = load;

addEventListener("keydown", (e) => {
  if (!font || drag) return;
  const key = e.key.toLowerCase(), typing = e.target.matches("input:not([type=checkbox]), select");
  let run;
  if (e.ctrlKey || e.metaKey) run = key === "s" ? save : typing ? null : { z: e.shiftKey ? $("redo").onclick : $("undo").onclick, y: $("redo").onclick, c: copy, v: paste }[key];
  else if (!typing && !e.altKey) {
    const name = { p: "pen", l: "line", r: "box", f: "fill", s: "select" }[key];
    run = name ? () => pick(name) : key === "delete" && area ? $("clear").onclick : null;
  }
  if (!run) return;
  e.preventDefault();
  run();
});
addEventListener("beforeunload", (e) => font && format(font) !== saved && e.preventDefault());

load();
