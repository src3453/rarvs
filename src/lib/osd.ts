// OSD (画面表示) の要素・ドット絵のデータ。形は Rust 側の OsdParams (rarvs-osd/src/params.rs) と同じ。

export type OsdStage = "tape" | "composite" | "capture" | "direct";
export type OsdAnchor = "start" | "center" | "end";
export type OsdSmoothing = "none" | "saa5050" | "epx" | "mmpx" | "omniscale";
export type OsdDrive = "fixed" | "animate" | "battery" | "tape";
export type OsdMeterSource = "audio" | "simulated" | "battery" | "tape";

export type OsdText = { type: "text"; text: string };
export type OsdGraphicUse = { type: "graphic"; graphic: string; drive: OsdDrive; frame: number; fps: number };
export type OsdMeter = {
  type: "meter";
  source: OsdMeterSource;
  mono: boolean;
  vertical: boolean;
  length: number;
  thickness: number;
  gap: number;
  segments: number;
  min_db: number;
  high_from: number;
  color_high: string;
  color_off: string;
  peak_hold: boolean;
};

/** 四角。大きさは画面の % */
export type OsdBox = { type: "box"; w: number; h: number };
/** 画像ファイル。高さは画面の % */
export type OsdImage = { type: "image"; path: string; h: number };
export type OsdScroll = "none" | "left" | "up";

export type OsdElement = {
  name: string;
  enabled: boolean;
  stage: OsdStage;
  x: number;
  y: number;
  align: OsdAnchor;
  valign: OsdAnchor;
  size: number;
  width: number;
  height: number;
  /** 字間・行間に足すドット数 */
  letter_spacing: number;
  line_spacing: number;
  font: string;
  font_index: number;
  font_dots: number;
  smoothing: OsdSmoothing;
  smoothing_scale: number;
  color: string;
  bg: string;
  edge: string;
  edge_width: number;
  shadow: string;
  shadow_offset: number;
  bg_pad: number;
  opacity: number;
  blink_hz: number;
  blink_duty: number;
  blink_when: "always" | "battery_low" | "tape_low";
  scroll: OsdScroll;
  /** 流す速さ [画面の幅か高さの % / 秒] */
  scroll_speed: number;
  scroll_repeat: boolean;
  content: OsdText | OsdGraphicUse | OsdMeter | OsdBox | OsdImage;
};

export type OsdTransport = "loading" | "play" | "cue" | "review" | "still" | "stop";
export type OsdTransitionKind = "cut" | "fade" | "wipe" | "left" | "right" | "top" | "bottom";
export type OsdTransition = { kind: OsdTransitionKind; seconds: number };

/** ページを出す条件。指定したものがすべて揃ったときに出す */
export type OsdWhen = {
  manual: boolean;
  /** 空 = どの動作でも */
  transport: OsdTransport[];
  recording: boolean | null;
  tracking: boolean;
  tape_low: boolean;
  battery_low: boolean;
  /** 映像の中の位置 [秒] */
  from: number | null;
  to: number | null;
};

/** 条件で出し入れする、要素の束 */
export type OsdPage = {
  id: string;
  name: string;
  enabled: boolean;
  elements: OsdElement[];
  when: OsdWhen;
  /** 同じ番号のページは同時に 1 つしか出さない (0 = 関係なく出す) */
  group: number;
  delay: number;
  /** 出している長さ [秒] (0 = 条件が揃っているあいだ) */
  hold: number;
  enter: OsdTransition;
  leave: OsdTransition;
};

/** 出ているページと、スクリプトの状態 (Rust 側の director::Status) */
export type OsdStatus = { shown: string[]; script_error: string | null; log: string[] };

export type OsdGraphic = {
  id: string;
  name: string;
  width: number;
  height: number;
  /** "fg" / "edge" は、使う要素の文字色・縁取りの色 */
  palette: string[];
  /** コマ → 行。1 文字 = 1 ドット (palette の番号を 36 進で書く。"." は透明) */
  frames: string[][];
};

export type OsdSim = {
  tape_minutes: number;
  tape_used: number;
  tape_low: number;
  battery_start: number;
  battery_minutes: number;
  battery_low: number;
  rate: number;
};

export type OsdParams = {
  enabled: boolean;
  mode: OsdStage;
  markup: string;
  scale: number;
  width: number;
  height: number;
  letter_spacing: number;
  line_spacing: number;
  opacity: number;
  start_datetime: string;
  font: string;
  font_index: number;
  font_dots: number;
  smoothing: OsdSmoothing;
  smoothing_scale: number;
  /** いつも出す要素 */
  elements: OsdElement[];
  pages: OsdPage[];
  /** ページを切り替える Lua */
  script: string;
  /** 日付と時刻の元。wall = いまの時刻 */
  clock: "start" | "wall";
  graphics: OsdGraphic[];
  sim: OsdSim;
};

/** 内蔵の書体 (Rust 側の face::open と同じ名前)。ほかの値はフォントファイルのパス */
export const BUILTIN_FONTS: { value: string; key: string; ja: string }[] = [
  { value: "", key: "osdEd.font.vcr", ja: "内蔵 RARVS OSD (16 ドット)" },
  { value: "jiskan16", key: "osdEd.font.jiskan16", ja: "内蔵 jiskan16 (漢字 16 ドット)" },
  { value: "jiskan24", key: "osdEd.font.jiskan24", ja: "内蔵 jiskan24 (漢字 24 ドット)" },
  { value: "rarvs_osd_modern_regular", key: "osdEd.font.modern", ja: "内蔵 RARVS OSD Modern" },
  { value: "rarvs_osd_modern_bold", key: "osdEd.font.modernBold", ja: "内蔵 RARVS OSD Modern (太字)" },
  { value: "rarvs_osd_modern_half_regular", key: "osdEd.font.modernHalf", ja: "内蔵 RARVS OSD Modern 1:2" },
  { value: "rarvs_osd_modern_half_bold", key: "osdEd.font.modernHalfBold", ja: "内蔵 RARVS OSD Modern 1:2 (太字)" },
  { value: "5x7", key: "osdEd.font.5x7", ja: "内蔵 5×7 ドット" },
];

/** 画像の要素で読めるもの */
export const IMAGE_FILES = ["png", "jpg", "jpeg", "bmp", "webp"];

export const isFontFile = (font: string) => !BUILTIN_FONTS.some((f) => f.value === font.trim());
/** 漢字 ROM の字形。選んだ時は、当時の機器と同じくドットのまま見せる (補間はあとから付けられる) */
export const isKanjiRom = (font: string) => font === "jiskan16" || font === "jiskan24";

/** 角の補間の方式と、選べる倍率 */
export const SMOOTHINGS: { value: OsdSmoothing; label: string; scales: number[] }[] = [
  { value: "none", label: "", scales: [] },
  { value: "saa5050", label: "SAA5050", scales: [] },
  { value: "epx", label: "Scale2x / 3x (EPX)", scales: [2, 3, 4, 6] },
  { value: "mmpx", label: "MMPX", scales: [2, 4] },
  { value: "omniscale", label: "OmniScale", scales: [2, 3, 4, 5, 6] },
];

/** その方式で実際に使われる倍率 (Rust 側の Smoothing::new と同じ丸め方) */
export function usedScale(kind: OsdSmoothing, scale: number): number {
  const scales = SMOOTHINGS.find((s) => s.value === kind)?.scales ?? [];
  return scales.filter((s) => s <= scale).at(-1) ?? scales[0] ?? 1;
}

export function element(over: Partial<OsdElement> = {}): OsdElement {
  return {
    name: "",
    enabled: true,
    stage: "direct",
    x: 10,
    y: 10,
    align: "start",
    valign: "start",
    size: 2,
    width: 1,
    height: 1,
    letter_spacing: 0,
    line_spacing: 0,
    font: "",
    font_index: 0,
    font_dots: 16,
    smoothing: "saa5050",
    smoothing_scale: 4,
    color: "#ffffff",
    bg: "",
    edge: "#000000",
    edge_width: 2,
    shadow: "",
    shadow_offset: 3,
    bg_pad: 4,
    opacity: 1,
    blink_hz: 0,
    blink_duty: 0.5,
    blink_when: "always",
    scroll: "none",
    scroll_speed: 15,
    scroll_repeat: true,
    content: { type: "text", text: "" },
    ...over,
  };
}

export function text(value: string): OsdText {
  return { type: "text", text: value };
}

export function meter(over: Partial<OsdMeter> = {}): OsdMeter {
  return {
    type: "meter",
    source: "audio",
    mono: false,
    vertical: false,
    length: 47,
    thickness: 3,
    gap: 2,
    segments: 16,
    min_db: -40,
    high_from: 0.8,
    color_high: "#ff4040",
    color_off: "#00000080",
    peak_hold: true,
    ...over,
  };
}

export function graphicUse(graphic: string, over: Partial<OsdGraphicUse> = {}): OsdGraphicUse {
  return { type: "graphic", graphic, drive: "fixed", frame: 0, fps: 4, ...over };
}

export function box(w: number, h: number): OsdBox {
  return { type: "box", w, h };
}

// ---- ページ ----

export const TRANSPORTS: { value: OsdTransport; key: string; ja: string }[] = [
  { value: "loading", key: "osdEd.transport.loading", ja: "装填中" },
  { value: "play", key: "osdEd.transport.play", ja: "再生" },
  { value: "cue", key: "osdEd.transport.cue", ja: "早送り" },
  { value: "review", key: "osdEd.transport.review", ja: "巻き戻し" },
  { value: "still", key: "osdEd.transport.still", ja: "一時停止" },
  { value: "stop", key: "osdEd.transport.stop", ja: "停止" },
];

export const TRANSITIONS: { value: OsdTransitionKind; key: string; ja: string }[] = [
  { value: "cut", key: "osdEd.transition.cut", ja: "すぐに" },
  { value: "fade", key: "osdEd.transition.fade", ja: "フェード" },
  { value: "wipe", key: "osdEd.transition.wipe", ja: "ワイプ" },
  { value: "left", key: "osdEd.transition.left", ja: "左の端" },
  { value: "right", key: "osdEd.transition.right", ja: "右の端" },
  { value: "top", key: "osdEd.transition.top", ja: "上の端" },
  { value: "bottom", key: "osdEd.transition.bottom", ja: "下の端" },
];

type PageInit = Partial<Omit<OsdPage, "when">> & { when?: Partial<OsdWhen> };

export function page({ when, ...over }: PageInit = {}): OsdPage {
  return {
    id: "page",
    name: "",
    enabled: true,
    elements: [],
    when: { manual: false, transport: [], recording: null, tracking: false, tape_low: false, battery_low: false, from: null, to: null, ...when },
    group: 0,
    delay: 0,
    hold: 0,
    enter: { kind: "cut", seconds: 0.5 },
    leave: { kind: "cut", seconds: 0.5 },
    ...over,
  };
}

/** ページを足し、その id を返す。同じ id があれば番号を付ける */
export function addPage(list: OsdPage[], p: OsdPage, at = list.length): string {
  let id = p.id;
  for (let n = 2; list.some((x) => x.id === id); n++) id = `${p.id}${n}`;
  list.splice(at, 0, { ...structuredClone(p), id });
  return id;
}

/** ページを含む、すべての要素 */
export const allElements = (osd: OsdParams) => [...osd.elements, ...osd.pages.flatMap((p) => p.elements)];

/** 文字に差し込める値 */
export const TOKENS: { token: string; key: string; ja: string }[] = [
  { token: "{counter}", key: "osdEd.token.counter", ja: "カウンタ (H:MM:SS)" },
  { token: "{tc}", key: "osdEd.token.tc", ja: "タイムコード" },
  { token: "{hh:1}:{mm}:{ss}", key: "osdEd.token.tcHms", ja: "タイムコード (1:02:03)" },
  { token: "{hh:1}:{mm}:{ss}{sep}{ff}", key: "osdEd.token.tcShort", ja: "タイムコード (1:02:03;04)" },
  { token: "{frame:6}", key: "osdEd.token.frame", ja: "通しのフレーム数 (6 桁)" },
  { token: "{date}", key: "osdEd.token.date", ja: "日付 (AUG.12 1995)" },
  { token: "{MON} {D}.{Y}", key: "osdEd.token.dateParts", ja: "日付 (AUG 12.1995)" },
  { token: "{time}", key: "osdEd.token.time", ja: "時刻 (24 時間)" },
  { token: "{ampm} {h12}:{m}:{s}", key: "osdEd.token.time12", ja: "時刻 (AM / PM)" },
  { token: "{remain}", key: "osdEd.token.remain", ja: "テープの残り (H:MM)" },
  { token: "{remain_min}", key: "osdEd.token.remainMin", ja: "テープの残り (分)" },
  { token: "{var:name}", key: "osdEd.token.var", ja: "スクリプトの決めた値" },
  { token: "{battery}", key: "osdEd.token.battery", ja: "バッテリーの残り (%)" },
];

// ---- ドット絵 ----

export const CLEAR = ".";
export const MAX_COLORS = 36;
export const MAX_GRAPHIC = 96;

export function blankFrame(w: number, h: number): string[] {
  return Array.from({ length: h }, () => CLEAR.repeat(w));
}

export function dotAt(frame: string[], x: number, y: number): string {
  return frame[y]?.[x] ?? CLEAR;
}

/** 行の長さと数を大きさに合わせる (はみ出しは切り、足りない所は透明) */
export function fitFrame(frame: string[], w: number, h: number): string[] {
  return Array.from({ length: h }, (_, y) => (frame[y] ?? "").slice(0, w).padEnd(w, CLEAR));
}

export function withDots(frame: string[], dots: [number, number][], ch: string): string[] {
  const rows = frame.map((r) => [...r]);
  for (const [x, y] of dots) if (rows[y]?.[x] !== undefined) rows[y][x] = ch;
  return rows.map((r) => r.join(""));
}

/** 2 点を結ぶドット */
export function lineDots(x0: number, y0: number, x1: number, y1: number): [number, number][] {
  const n = Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0));
  return Array.from({ length: n + 1 }, (_, i) => {
    const t = n ? i / n : 0;
    return [Math.round(x0 + (x1 - x0) * t), Math.round(y0 + (y1 - y0) * t)];
  });
}

/** (x, y) とつながった同じ色のドット */
export function regionDots(frame: string[], x: number, y: number): [number, number][] {
  const target = dotAt(frame, x, y);
  const w = frame[0]?.length ?? 0;
  const seen = new Set<number>();
  const stack: [number, number][] = [[x, y]];
  const out: [number, number][] = [];
  while (stack.length) {
    const [px, py] = stack.pop()!;
    if (px < 0 || py < 0 || px >= w || py >= frame.length || seen.has(py * w + px) || frame[py][px] !== target) continue;
    seen.add(py * w + px);
    out.push([px, py]);
    stack.push([px + 1, py], [px - 1, py], [px, py + 1], [px, py - 1]);
  }
  return out;
}

export function shiftFrame(frame: string[], dx: number, dy: number): string[] {
  return frame.map((r, y) => [...r].map((_, x) => dotAt(frame, x - dx, y - dy)).join(""));
}

/** 色を 1 つ消す。その色のドットは透明にし、後ろの番号を詰める */
export function dropColor(g: OsdGraphic, index: number) {
  g.palette.splice(index, 1);
  g.frames = g.frames.map((f) =>
    f.map((r) =>
      [...r]
        .map((c) => {
          const i = c === CLEAR ? -1 : parseInt(c, 36);
          return i < index || Number.isNaN(i) ? c : i === index ? CLEAR : (i - 1).toString(36);
        })
        .join(""),
    ),
  );
}

/** ドット絵を足し、その id を返す。同じ絵がもうあればそれを使う */
export function addGraphic(list: OsdGraphic[], g: OsdGraphic): string {
  const look = (x: OsdGraphic) => JSON.stringify([x.palette, x.frames]);
  const same = g.id === "graphic" ? undefined : list.find((x) => look(x) === look(g));
  if (same) return same.id;
  let id = g.id;
  for (let n = 2; list.some((x) => x.id === id); n++) id = `${g.id}-${n}`;
  list.push({ ...structuredClone(g), id });
  return id;
}

export function newGraphic(name: string): OsdGraphic {
  return { id: "graphic", name, width: 16, height: 16, palette: ["fg", "edge"], frames: [blankFrame(16, 16)] };
}

/** ビデオカメラの表示にある、カセットの絵 */
export function cassette(name: string): OsdGraphic {
  return {
    id: "cassette",
    name,
    width: 19,
    height: 13,
    palette: ["fg", "edge"],
    frames: [
      [
        "1111111111111111111",
        "1000000000000000001",
        "1000000000000000001",
        "1000111000001110001",
        "1001111100011111001",
        "1011101110111011101",
        "1011000110110001101",
        "1011101110111011101",
        "1001111111111111001",
        "1000111111111110001",
        "1000000000000000001",
        "1000000000000000001",
        "1111111111111111111",
      ],
    ],
  };
}

/** バッテリー。コマ 0 が空、最後のコマが満タン */
export function battery(name: string, segments = 3): OsdGraphic {
  const seg = 7;
  const w = 3 + segments * (seg + 1) + 1;
  const h = 13;
  const frame = (full: number) =>
    Array.from({ length: h }, (_, y) =>
      Array.from({ length: w }, (_, x) => {
        const nub = y >= 3 && y <= h - 4;
        if (x < 3) return !nub ? CLEAR : x === 0 || y === 3 || y === h - 4 ? "1" : full === segments ? "0" : CLEAR;
        if (y === 0 || y === h - 1 || x === w - 1) return "1";
        if (x === 3) return nub && y > 3 && y < h - 4 ? (full === segments ? "0" : CLEAR) : "1";
        const at = Math.floor((x - 4) / (seg + 1));
        if ((x - 4) % (seg + 1) === seg) return "1";
        // 端子のある左から減っていく
        return segments - at <= full ? "0" : CLEAR;
      }).join(""),
    );
  return {
    id: "battery",
    name,
    width: w,
    height: h,
    palette: ["fg", "edge"],
    frames: Array.from({ length: segments + 1 }, (_, i) => frame(i)),
  };
}

// ---- マークアップを要素に分ける ----

const PAIRED = ["color", "bg", "edge", "shadow", "size", "width", "height", "spacing", "leading", "blink"];

/** 全体を囲むタグを要素の属性に移す */
function hoist(e: OsdElement, body: string): string {
  for (;;) {
    const m = /^<(color|bg|edge|shadow|size|width|height|spacing|leading)=([^<>]+)>([\s\S]*)<\/\1>$/.exec(body);
    if (!m || new RegExp(`</?${m[1]}[=>]`).test(m[3])) return body;
    const [, tag, value, inner] = m;
    const n = Number(value);
    if (tag === "size") e.size = Math.min(8, Math.max(1, Math.round(n) || 1));
    else if (tag === "width" || tag === "height") e[tag] *= n || 1;
    else if (tag === "spacing") e.letter_spacing = n || 0;
    else if (tag === "leading") e.line_spacing = n || 0;
    else e[tag as "color" | "bg" | "edge" | "shadow"] = value.trim();
    body = inner;
  }
}

/** `<pos=X,Y>` ごとに要素へ分ける。`w`×`h` は方式の画像の大きさ */
export function splitMarkup(osd: OsdParams, w: number, h: number): OsdElement[] {
  const out: OsdElement[] = [];
  let open: { tag: string; raw: string }[] = [];
  let align: OsdAnchor = "start";
  let pos: [number, number] = [0, 0];
  let prefix = "";
  let body = "";
  const flush = () => {
    // 先頭・末尾の改行は次の <pos> までのもので、表示には出ない
    const inner = body.replace(/\s+$/, "");
    const visible = inner.replace(/<[^<>]*>/g, "").trim();
    if (visible) {
      const e = element({
        stage: osd.mode,
        x: (pos[0] / w) * 100,
        y: (pos[1] / h) * 100,
        align,
        size: osd.scale,
        width: osd.width,
        height: osd.height,
        letter_spacing: osd.letter_spacing,
        line_spacing: osd.line_spacing,
        font: osd.font,
        font_index: osd.font_index,
        font_dots: osd.font_dots,
        smoothing: osd.smoothing,
        smoothing_scale: osd.smoothing_scale,
        edge: "",
      });
      const close = [...open].reverse().map((o) => `</${o.tag}>`).join("");
      e.content = text(hoist(e, prefix + inner + close));
      out.push(e);
    }
    prefix = open.map((o) => o.raw).join("");
    body = "";
  };
  for (const part of osd.markup.split(/(\\.|<[^<>]*>)/s)) {
    const p = /^<pos=\s*(-?[\d.]+)\s*,\s*(-?[\d.]+)\s*>$/.exec(part);
    const a = /^<align=(left|center|right)>$/.exec(part);
    const start = /^<(\w+)(?:=[^<>]*)?>$/.exec(part);
    const end = /^<\/(\w+)>$/.exec(part);
    if (p) {
      flush();
      pos = [Number(p[1]), Number(p[2])];
    } else if (a) {
      align = a[1] === "left" ? "start" : a[1] === "right" ? "end" : "center";
    } else {
      if (start && PAIRED.includes(start[1])) open.push({ tag: start[1], raw: part });
      else if (end) {
        const i = open.map((o) => o.tag).lastIndexOf(end[1]);
        if (i >= 0) open = open.filter((_, k) => k !== i);
      }
      body += part;
    }
  }
  flush();
  return out;
}

// ---- テンプレート ----

export type OsdTemplate = { key: string; ja: string; build: () => { elements: OsdElement[]; graphics: OsdGraphic[] } };

type Namer = (key: string, ja: string) => string;

export function templates(t: Namer): OsdTemplate[] {
  const name = {
    tape: () => t("osdEd.name.tapeIcon", "テープ"),
    battery: () => t("osdEd.name.battery", "バッテリー"),
    speed: () => t("osdEd.name.speed", "テープ速度"),
    state: () => t("osdEd.name.state", "再生の状態"),
    counter: () => t("osdEd.name.counter", "カウンタ"),
    date: () => t("osdEd.name.date", "日付"),
    time: () => t("osdEd.name.time", "時刻"),
    remain: () => t("osdEd.name.remain", "テープの残り"),
    level: () => t("osdEd.name.level", "レベルメーター"),
    rec: () => t("osdEd.name.rec", "録画中"),
  };
  // 参考にした機種の文字の大きさ (高さは画面の約 6 %)
  const big = { size: 2, width: 1.05, height: 1.25 };
  const icon = { size: 1, width: 1.45, height: 1.45, edge_width: 0 };
  return [
    {
      key: "osdEd.template.camcorder",
      ja: "ビデオカメラの再生 (日時はテープに記録)",
      build: () => ({
        graphics: [cassette(name.tape()), battery(name.battery())],
        elements: [
          element({ ...big, name: name.date(), stage: "tape", x: 17, y: 86, content: text("{MON} {D}.{Y}") }),
          element({ ...big, name: name.time(), stage: "tape", x: 83.5, y: 86, align: "end", content: text("{ampm} {h12}:{m}:{s}") }),
          element({ ...icon, name: name.tape(), x: 17, y: 11, content: graphicUse("cassette") }),
          element({
            ...icon, name: name.battery(), x: 27, y: 11, blink_hz: 1, blink_when: "battery_low",
            content: graphicUse("battery", { drive: "battery" }),
          }),
          element({ ...big, name: "TBC", x: 17, y: 18.5, color: "#18d818", content: text("TBC") }),
          element({ ...big, name: name.speed(), x: 65, y: 11, content: text("EP") }),
          element({ ...big, name: name.state(), x: 77.5, y: 11, content: text("▶") }),
          element({ ...big, name: name.counter(), x: 83.5, y: 18.5, align: "end", content: text("{counter}") }),
        ],
      }),
    },
    {
      key: "osdEd.template.recording",
      ja: "ビデオカメラの撮影",
      build: () => ({
        graphics: [battery(name.battery())],
        elements: [
          element({ ...icon, name: name.battery(), x: 10, y: 10, blink_hz: 1, blink_when: "battery_low", content: graphicUse("battery", { drive: "battery" }) }),
          element({ name: name.rec(), x: 50, y: 10, align: "center", color: "#ff3030", blink_hz: 0.5, blink_duty: 0.7, content: text("●REC") }),
          element({ name: name.counter(), x: 90, y: 10, align: "end", content: text("{counter}") }),
          element({ name: name.remain(), x: 90, y: 16, align: "end", blink_hz: 1, blink_when: "tape_low", content: text("{remain_min}min") }),
          element({ name: name.level(), x: 10, y: 90, valign: "end", content: meter() }),
          element({ name: name.date(), x: 90, y: 90, align: "end", valign: "end", content: text("{MON}.{D} {Y}") }),
        ],
      }),
    },
    {
      key: "osdEd.template.deck",
      ja: "据え置きデッキの再生",
      build: () => ({
        graphics: [],
        elements: [
          element({ name: name.state(), stage: "composite", x: 8, y: 10, size: 3, content: text("▶") }),
          element({ name: name.speed(), stage: "composite", x: 92, y: 10, align: "end", color: "#99ccff", content: text("SP") }),
          element({ name: name.counter(), stage: "composite", x: 8, y: 90, valign: "end", content: text("{counter}") }),
          element({ name: name.remain(), stage: "composite", x: 92, y: 90, align: "end", valign: "end", content: text("REMAIN {remain}") }),
        ],
      }),
    },
    {
      key: "osdEd.template.deckKanji",
      ja: "据え置きデッキの再生 (漢字)",
      build: () => {
        const kanji = { font: "jiskan16", smoothing: "none" } as const;
        return {
          graphics: [],
          elements: [
            element({ ...kanji, name: name.state(), x: 79.5, y: 11, width: 0.95, height: 4 / 3, letter_spacing: 8, content: text("再生") }),
            element({ ...kanji, name: name.speed(), x: 11, y: 90, valign: "end", width: 0.75, height: 1.15, content: text("標準") }),
          ],
        };
      },
    },
  ];
}
