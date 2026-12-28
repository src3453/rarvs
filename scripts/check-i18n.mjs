// 英訳・OSD ラベル・プリセットの漏れを調べる。漏れがあれば一覧を出して終了コード 1 で終わる。
//   npm run check:i18n
//
// 調べるもの:
//   - params.ts の見出し・説明・選択肢・単位・ヘルプの英訳 (i18n/en.ts, en-help.ts)
//   - 画面の文言 t("key", "日本語") の英訳 (i18n/en-chrome.ts) と、t() を通していない日本語
//   - エンジン (Rust) が返すエラー文の英訳 (i18n/en-engine.ts)
//   - イマーシブモードの OSD ラベル: 有無・使える文字・長さ (osdText.ts, presets.ts)
//   - プリセットの path・値の範囲・選択肢
//   - どこからも使われなくなった対訳
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const load = (path) => import(pathToFileURL(join(root, path)).href);
const { groups, help, pathSwitches } = await load("src/lib/params.ts");
const { presetCategories } = await load("src/lib/presets.ts");
const { en } = await load("src/lib/i18n/en.ts");
const { engine } = await load("src/lib/i18n/en-engine.ts");
const osd = await load("src/lib/osdText.ts");

const JA = /[ぁ-んァ-ヶ一-龠]/;
/** OSD の幅 (Immersive.svelte の COLS - VALUE_COLS - 2 と VALUE_COLS) */
const OSD_LABEL = 16;
const OSD_VALUE = 12;

const problems = new Map();
function report(kind, what) {
  if (!problems.has(kind)) problems.set(kind, new Set());
  problems.get(kind).add(what);
}

function need(kind, table, key, what = key) {
  const text = table?.[key];
  if (!text) report(`${kind}の英訳がない`, what);
  else if (JA.test(text)) report(`${kind}の英訳に日本語が残っている`, what);
}

function checkOsd(label, max, what) {
  if (!label) return report("OSD のラベルがない", what);
  if (!osd.osdSafe(label)) report("OSD のフォントにない文字がある", `${what}: ${label}`);
  else if (osd.osdLen(osd.toOsd(label)) > max) report(`OSD のラベルが ${max} 文字を超えている`, `${what}: ${label}`);
}

function unused(kind, table, keys) {
  for (const key of Object.keys(table)) if (!keys.has(key)) report(`使われていない${kind}`, key);
}

// ---- パラメータ ----
const controls = new Map(groups.flatMap((g) => g.controls.map((c) => [c.path, c])));
const P = en.params;
for (const g of groups) {
  need("グループの見出し", P.groups, g.title);
  if (g.note) need("グループの説明", P.notes, g.title);
  checkOsd(osd.groupLabels[g.title], 28, `グループ「${g.title}」`);
}
for (const c of controls.values()) {
  need("項目名", P.labels, c.path, `${c.path} (${c.label})`);
  if (help[c.path]) need("ヘルプ", P.help, c.path);
  // 記号だけの単位 (µs, ° など) は訳さなくてよい
  if (c.unit && JA.test(c.unit)) need("単位", P.units, c.unit, `${c.unit} (${c.path})`);
  if (c.unit) {
    for (const unit of [c.unit, P.units[c.unit] ?? c.unit]) {
      if (osd.osdUnit(unit).includes("?")) report("OSD で表示できない単位", `${unit} (${c.path})`);
    }
  }
  // 文字の入力が要るものは OSD に出ない
  if (["range", "bool", "select"].includes(c.kind)) checkOsd(osd.controlLabels[c.path], OSD_LABEL, `${c.path} (${c.label})`);
  for (const o of c.options ?? []) {
    const what = `${c.path} = ${o.value} (${o.label})`;
    if (JA.test(o.label)) need("選択肢", P.options[c.path], o.value, what);
    const own = osd.optionLabels[c.path]?.[o.value];
    if (!own && JA.test(o.label) && !osd.osdSafe(o.label)) report("OSD のラベルがない", what);
    else checkOsd(own ?? osd.optionLabel(c.path, o.value, o.label), OSD_VALUE, what);
    const english = P.options[c.path]?.[o.value] ?? o.label;
    checkOsd(osd.optionLabelEn(c.path, o.value, english, OSD_VALUE), OSD_VALUE, `${what} (en)`);
  }
}
// 経路スイッチには、グループにない項目 (CRT) もある
for (const c of pathSwitches) need("項目名", P.labels, c.path, `${c.path} (${c.label})`);
const paths = new Set([...controls.keys(), ...pathSwitches.map((c) => c.path)]);
unused("ヘルプ", help, paths);
unused("グループの英訳", P.groups, new Set(groups.map((g) => g.title)));
unused("グループの説明の英訳", P.notes, new Set(groups.filter((g) => g.note).map((g) => g.title)));
unused("項目名の英訳", P.labels, paths);
unused("グループの OSD ラベル", osd.groupLabels, new Set(groups.map((g) => g.title)));
unused("項目の OSD ラベル", osd.controlLabels, new Set(controls.keys()));

// ---- プリセット ----
function checkDiff(name, diff, prefix = "") {
  for (const [key, value] of Object.entries(diff)) {
    const path = prefix + key;
    const c = controls.get(path);
    if (!c) {
      if (value && typeof value === "object" && !Array.isArray(value)) checkDiff(name, value, `${path}.`);
      else report("プリセットの項目が存在しない", `${name}: ${path}`);
    } else if (c.kind === "range" && !(value >= c.min && value <= c.max)) {
      report("プリセットの値が範囲外", `${name}: ${path} = ${value} (${c.min}〜${c.max})`);
    } else if (c.kind === "select" && !c.options.some((o) => o.value === value)) {
      report("プリセットの選択肢が存在しない", `${name}: ${path} = ${value}`);
    }
  }
}
const names = new Set();
for (const c of presetCategories) {
  need("プリセットのカテゴリ", P.presetCategories, c.name);
  for (const lang of ["ja", "en"]) checkOsd(c.osd[lang], OSD_LABEL, `カテゴリ「${c.name}」(${lang})`);
  for (const p of c.presets) {
    if (names.has(p.name)) report("プリセットの名前が重複している", p.name);
    names.add(p.name);
    need("プリセット名", P.presets, p.name);
    need("プリセットの説明", P.presetNotes, p.note);
    for (const lang of ["ja", "en"]) checkOsd(p.osd[lang], OSD_VALUE, `プリセット「${p.name}」(${lang})`);
    checkDiff(p.name, p.diff);
  }
}
unused("プリセット名の英訳", P.presets, names);
unused("プリセットの説明の英訳", P.presetNotes, new Set(presetCategories.flatMap((c) => c.presets.map((p) => p.note))));

// 差し込みは名前を問わず同じとみなす ({e} と {} と {error:?})
const shape = (s) => s.replace(/\{[^}]*\}/g, "{}");
const translated = new Set(engine.map(([ja]) => shape(ja)));

// ---- 画面の文言 ----
function files(dir, ext) {
  return readdirSync(join(root, dir), { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(`${dir}/${e.name}`, ext) : ext.test(e.name) ? [`${dir}/${e.name}`] : [],
  );
}
const read = (path) => readFileSync(join(root, path), "utf8").replace(/\r\n/g, "\n");
/** コメントを、行番号を保ったまま空白にする (URL などの :// は残す) */
const stripComments = (s) =>
  s
    .replace(/<!--[\s\S]*?-->|\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "))
    .replace(/(^|[\s;{}(),])\/\/[^\n]*/g, (m, head) => head);

const DATA = /\/i18n\/|\/i18n\.svelte\.ts$|\/(params|presets|osdText|osd|search|tooltip)\.ts$/;
const sources = [...files("src", /\.(svelte|ts)$/), ...files("mobile/drawer", /\.svelte$/)];
const allSource = sources.map(read).join("\n");
for (const path of sources.filter((p) => !DATA.test(p))) {
  const text = stripComments(read(path));
  for (const [, key] of text.matchAll(/\bt\(\s*"([^"]+)"/g)) need("画面の文言", en.chrome, key, `${key} (${path})`);
  // キーと日本語の組を並べた表: 同じ行にある "a.b" の形の文字列はすべてキー
  for (const line of text.split("\n")) {
    if (!/\b(?:ja|ja[A-Z]\w*|\w+Ja): "|\["[\w.]+", "[^"]*"\]/.test(line)) continue;
    for (const [, key] of line.matchAll(/"([a-z]\w*(?:\.\w+)+)"/g)) need("画面の文言", en.chrome, key, `${key} (${path})`);
  }
  // t() の引数、キーと組にした表 ({ key, ja } や ["key", "日本語"])、日本語名の表 (…_JA) を除いた残り
  const rest = text
    .replace(/\bt\(\s*(?:"[^"]*"|[\w.?]+)\s*,\s*(?:"[^"]*"|`[^`]*`)/g, (m) => m.replace(/[^\n]/g, " "))
    .replace(/\b(?:ja|ja[A-Z]\w*|\w+Ja): "[^"]*"/g, "")
    .replace(/\["[\w.]+", "[^"]*"\]/g, "")
    .replace(/\w+_JA\b[^=]*=\s*\{[\s\S]*?\n\s*\};/g, (m) => m.replace(/[^\n]/g, " "));
  rest.split("\n").forEach((line, i) => {
    const quoted = [...line.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
    // 言語名・比較用のグループ見出しや入力名・検索語・エンジンと同じ表で訳すエラー文
    const known = /<option value="ja">|\.title === "|\.startsWith\("|, text: "/.test(line) || quoted.some((s) => translated.has(shape(s)));
    if (JA.test(line) && !known) report("t() を通していない日本語", `${path}:${i + 1}: ${line.trim().slice(0, 100)}`);
  });
}
for (const [, key] of read("src/lib/osd.ts").matchAll(/key: "([\w.]+)", ja: "/g)) need("画面の文言", en.chrome, key, `${key} (src/lib/osd.ts)`);
// キーを変数で渡す t(p.key, p.ja) などは、キーの文字列そのものを探す
for (const key of Object.keys(en.chrome)) {
  if (!allSource.includes(`"${key}"`) && !allSource.includes(`\`${key.replace(/\.[^.]+$/, "")}.\${`)) report("使われていない画面の文言の英訳", key);
}
for (const [key, text] of Object.entries(en.chrome)) if (JA.test(text)) report("画面の文言の英訳に日本語が残っている", key);

// ---- エンジンのメッセージ ----
/** 画面に出ないもの: 入力名 (sourceName が訳す)、デバッグログ */
const NOT_SHOWN = /debuglog::push|unreachable!|SourceSpec::|let text = format!|途中で切れたフレーム|^\s*"(?:画像|動画): \{\}",/;
for (const path of [...files("src-tauri/src", /\.rs$/), "crates/rarvs-osd/src/face.rs"]) {
  const code = read(path).split(/^#\[cfg\(test\)\]\nmod /m)[0];
  stripComments(code).split("\n").forEach((line, i) => {
    if (NOT_SHOWN.test(line)) return;
    for (const [, text] of line.matchAll(/"((?:[^"\\]|\\.)*)"/g)) {
      if (JA.test(text) && !translated.has(shape(text))) report("エンジンのメッセージの英訳がない", `${path}:${i + 1}: ${text}`);
    }
  });
}

if (problems.size === 0) {
  console.log("翻訳・OSD・プリセットに漏れはありません");
} else {
  let total = 0;
  for (const [kind, items] of problems) {
    console.log(`\n${kind} (${items.size})`);
    for (const item of items) console.log(`  ${item}`);
    total += items.size;
  }
  console.log(`\n合計 ${total} 件`);
  process.exitCode = 1;
}
