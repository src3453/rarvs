// Writes the list behind the add-on's "All parameters" window (params.json) and
// when each parameter has an effect (active.json) from the definitions of the
// app (src/lib/params.ts and its English translation).
// Run it again after changing those:
//
//   node recamcorder/gmod/generate-params.mjs
import { writeFileSync } from "node:fs";
import { groups, help, isActive } from "../../src/lib/params.ts";
import { en } from "../../src/lib/i18n/en.ts";

/** Handled by the app around the engine, so they would do nothing in the game. */
const appOnly = /^(muse|wvhs|crt|image|source|deck)\.|^dvd\.gpu$|^audio\.(mono|codec_kbps)$|^output\.(screen_aspect$|aspect_mode$|bars\.)/;
/** Belong to the sliders of the add-on: changing them reloads all other defaults. */
const convars = { standard: "recam_tape_standard", "tape.format": "recam_tape_format" };

const t = en.params;
const both = (ja, english) => (english && english !== ja ? [ja, english] : [ja]);

function control(c) {
  const out = { p: c.path, l: both(c.label, t.labels[c.path]) };
  if (help[c.path]) out.h = both(help[c.path], t.help[c.path]);
  switch (c.kind) {
    case "range":
      Object.assign(out, { k: "range", min: c.min, max: c.max, step: c.step });
      if (c.unit) out.u = both(c.unit, t.units[c.unit]);
      break;
    case "bool":
      out.k = "bool";
      break;
    case "select":
      out.k = "select";
      out.o = c.options.map((o) => ({ v: o.value, l: both(o.label, t.options[c.path]?.[o.value]) }));
      if (convars[c.path]) {
        out.cv = convars[c.path];
        // The convar counts the options; "custom" is not one of its values.
        out.o = out.o.filter((o) => o.v !== "custom");
        // Formats added later keep the numbers of the older ones (knobs.rs), so they go last.
        const added = ["hi8_xr", "vhs_c", "svhs_c"];
        out.o.sort((a, b) => added.indexOf(a.v) - added.indexOf(b.v));
      }
      break;
    default:
      out.k = c.kind === "markup" ? "multiline" : "text";
  }
  return out;
}

/** The app draws the equalizer as a curve; here it is four bands of sliders. */
function equalizer(c) {
  return [0, 1, 2, 3].flatMap((i) => {
    const name = both(c.label, t.labels[c.path]);
    const band = (ja, english) => name.map((n, l) => `${n} ${i + 1}: ${l ? english : ja}`);
    const at = `${c.path}.${i}`;
    return [
      {
        p: `${at}.kind`, l: band("種類", "kind"), k: "select",
        o: [
          { v: "peaking", l: ["ピーキング", "Peaking"] },
          { v: "low_shelf", l: ["ローシェルフ", "Low shelf"] },
          { v: "high_shelf", l: ["ハイシェルフ", "High shelf"] },
        ],
      },
      { p: `${at}.freq_mhz`, l: band("周波数", "frequency"), k: "range", min: 0.1, max: 5, step: 0.01, u: ["MHz"] },
      { p: `${at}.gain_db`, l: band("利得", "gain"), k: "range", min: -12, max: 12, step: 0.1, u: ["dB"] },
      { p: `${at}.q`, l: band("Q", "Q"), k: "range", min: 0.3, max: 6, step: 0.05 },
    ];
  });
}

const range = (p, ja, english, min, max, step) => ({ p, l: [ja, english], k: "range", min, max, step });

/** Parameters of the engine that the app does not show as controls. */
const others = {
  t: ["その他 (アプリの画面にない項目)", "Others (not shown in the app)"],
  n: [
    "OSD のシミュレーションは、OSD の {battery} や {tape_left} などが使う値。カムコーダーの表示は、カムコーダーの設定の値を使う。",
    "The OSD simulation feeds {battery}, {tape_left} and similar in the OSD text. The camcorder's display uses the camcorder settings instead.",
  ],
  c: [
    range("seed", "乱数シード", "Random seed", 0, 9999, 1),
    range("osd.sim.battery_start", "OSD: 電池の初めの残量 (%)", "OSD: battery at the start (%)", 0, 100, 1),
    range("osd.sim.battery_minutes", "OSD: 電池の持ち時間 (分)", "OSD: battery life (min)", 1, 600, 1),
    range("osd.sim.battery_low", "OSD: 電池の警告 (%)", "OSD: battery warning (%)", 0, 100, 1),
    range("osd.sim.tape_minutes", "OSD: テープの長さ (分)", "OSD: tape length (min)", 1, 600, 1),
    range("osd.sim.tape_used", "OSD: 使用済みのテープ (分)", "OSD: tape already used (min)", 0, 600, 1),
    range("osd.sim.tape_low", "OSD: テープの警告 (分)", "OSD: tape warning (min)", 0, 60, 1),
    range("osd.sim.rate", "OSD: 時間の進む速さ", "OSD: speed of time", 0, 100, 0.1),
    { p: "osd.elements", l: ["OSD の部品 (JSON)", "OSD elements (JSON)"], k: "json" },
    { p: "osd.pages", l: ["OSD のページ (JSON)", "OSD pages (JSON)"], k: "json" },
    { p: "osd.graphics", l: ["OSD の画像 (JSON)", "OSD graphics (JSON)"], k: "json" },
  ],
};

const list = groups
  .map((g) => {
    const out = { t: both(g.title, t.groups[g.title]), c: g.controls.filter((c) => !appOnly.test(c.path)).flatMap((c) => (c.kind === "eq" ? equalizer(c) : [control(c)])) };
    if (g.note) out.n = both(g.note, t.notes[g.title]);
    return out;
  })
  .filter((g) => g.c.length > 0);
list.push(others);

const write = (name, text) => writeFileSync(new URL(`addon/data_static/recamcorder/${name}`, import.meta.url), text + "\n");
write("params.json", JSON.stringify(list, null, 1));

// The app decides with functions whether a parameter has an effect. Run them
// with every kind of value of the parameters they read, and store the answers
// as decision trees that the add-on can follow.

/** Kinds of values: [key in the tree, example]. The rules compare numbers only with 0. */
const kinds = {
  bool: () => [["on", true], ["off", false]],
  range: () => [["zero", 0], ["more", 1], ["less", -1]],
  text: () => [["empty", ""], ["text", "a.ttf"], ["collection", "a.ttc"]],
  select: (c) => c.o.map((o) => ["=" + o.v, o.v]),
};
const controls = new Map(list.flatMap((g) => g.c).map((c) => [c.p, c]));

class Unknown { constructor(path) { this.path = path; } }

/** Stands for the parameters: `known` answers, any other read throws Unknown. */
const probe = (known, prefix = "") =>
  new Proxy({}, {
    get(_, key) {
      const path = prefix + key;
      if (appOnly.test(path)) return false;
      if (known.has(path)) return known.get(path);
      if (controls.has(path)) throw new Unknown(path);
      if (![...controls.keys()].some((p) => p.startsWith(path + ".")) && !appOnly.test(path + ".")) throw new Error(`unknown parameter ${path}`);
      return probe(known, path + ".");
    },
  });

const nodes = [];
const index = new Map();

/** true, false, or the number (from 1) of a node. */
function tree(path, known = new Map()) {
  let read;
  try {
    return isActive(probe(known), path);
  } catch (e) {
    if (!(e instanceof Unknown)) throw e;
    read = e.path;
  }
  const c = controls.get(read);
  const branches = kinds[c.k](c).map(([key, value]) => [key, tree(path, new Map(known).set(read, value))]);
  const count = (v) => branches.filter((b) => b[1] === v).length;
  const usual = branches.map((b) => b[1]).sort((a, b) => count(b) - count(a))[0];
  const other = branches.filter((b) => b[1] !== usual);
  if (other.length === 0) return usual;
  const node = { p: read, k: c.k, b: Object.fromEntries(other), d: usual };
  const text = JSON.stringify(node);
  if (!index.has(text)) index.set(text, nodes.push(node));
  return index.get(text);
}

const paths = {};
for (const path of controls.keys()) {
  const answer = tree(path.replace(/\.bands\..*/, ".bands"));
  if (answer !== true) paths[path] = answer;
}
write("active.json", JSON.stringify({ nodes, paths }));
console.log(`${list.reduce((n, g) => n + g.c.length, 0)} parameters in ${list.length} groups`);
console.log(`${Object.keys(paths).length} of them depend on others (${nodes.length} nodes)`);
