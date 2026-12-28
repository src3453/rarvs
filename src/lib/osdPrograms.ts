// OSD のプログラム: 状況で切り替わるページと、必要ならスクリプトをまとめた見本。
// ページの id はスクリプトと操作のボタンから指すので、英数字にする。
import { battery, box, element, graphicUse, meter, page, text, type OsdElement, type OsdGraphic, type OsdPage, type OsdParams, type OsdTransport } from "#lib/osd.ts";

type Namer = (key: string, ja: string) => string;
export type OsdProgram = Pick<OsdParams, "elements" | "pages" | "script" | "clock"> & { graphics: OsdGraphic[] };
type Entry<T> = { key: string; ja: string; build: () => T };

const program = (over: Partial<OsdProgram>): OsdProgram => ({ elements: [], pages: [], script: "", clock: "start", graphics: [], ...over });

const KANJI = { font: "jiskan24", smoothing: "none", size: 1 } as const;
const fade = (seconds: number) => ({ kind: "fade", seconds }) as const;
const wipe = (seconds: number) => ({ kind: "wipe", seconds }) as const;

/** テロップなどのページ。「ページを追加」からも 1 枚ずつ足せる */
export function pagePresets(t: Namer): Entry<OsdPage>[] {
  return [
    {
      key: "osdEd.page.super", ja: "名前スーパー",
      build: () =>
        page({
          id: "name", name: t("osdEd.page.super", "名前スーパー"), when: { manual: true }, hold: 6, enter: wipe(0.4), leave: fade(0.4),
          elements: [
            element({ name: t("osdEd.name.band", "帯"), x: 10, y: 79, valign: "end", color: "#102a6ed0", edge: "", content: box(52, 18) }),
            element({ name: t("osdEd.name.line", "線"), x: 10, y: 79, valign: "end", color: "#ffd84a", edge: "", content: box(52, 0.8) }),
            element({ ...KANJI, name: t("osdEd.name.title", "肩書き"), x: 13, y: 62.5, color: "#ffe9a0", content: text(t("osdEd.sample.title", "ビデオ研究家")) }),
            element({ ...KANJI, name: t("osdEd.name.person", "名前"), x: 13, y: 77, valign: "end", width: 1.7, height: 1.7, letter_spacing: 2, content: text(t("osdEd.sample.person", "山田 太郎")) }),
          ],
        }),
    },
    {
      key: "osdEd.page.crawl", ja: "流れるテロップ",
      build: () =>
        page({
          id: "crawl", name: t("osdEd.page.crawl", "流れるテロップ"), when: { manual: true }, enter: fade(0.3), leave: fade(0.3),
          elements: [
            element({ name: t("osdEd.name.band", "帯"), x: 0, y: 91, valign: "end", color: "#000000b0", edge: "", content: box(100, 9) }),
            element({
              ...KANJI, name: t("osdEd.name.crawl", "流れる文字"), x: 50, y: 86.5, valign: "center", width: 1.3, height: 1.3, scroll: "left", scroll_speed: 14,
              content: text(t("osdEd.sample.crawl", "この番組は、ビデオテープに録画してお楽しみいただけます。")),
            }),
          ],
        }),
    },
    {
      key: "osdEd.page.flash", ja: "速報",
      build: () =>
        page({
          id: "flash", name: t("osdEd.page.flash", "速報"), when: { manual: true }, hold: 12, enter: fade(0.2), leave: fade(0.2),
          elements: [
            element({ ...KANJI, name: t("osdEd.name.flash", "見出し"), x: 36, y: 10, width: 1.2, height: 1.2, color: "#ffffff", bg: "#c01818", bg_pad: 5, edge: "", blink_hz: 1.5, blink_duty: 0.75, content: text(t("osdEd.sample.flash", "ニュース速報")) }),
            element({ ...KANJI, name: t("osdEd.text", "文字"), x: 36, y: 19, width: 1.2, height: 1.2, line_spacing: 2, content: text(t("osdEd.sample.flashText", "ここに速報の本文を書く\n2 行目")) }),
          ],
        }),
    },
    {
      key: "osdEd.page.clock", ja: "時計",
      build: () =>
        page({
          id: "clock", name: t("osdEd.page.clock", "時計"),
          elements: [element({ name: t("osdEd.name.time", "時刻"), x: 9, y: 9, size: 3, edge_width: 3, content: text("{h}:{m}") })],
        }),
    },
    {
      key: "osdEd.page.roll", ja: "スタッフロール",
      build: () =>
        page({
          id: "roll", name: t("osdEd.page.roll", "スタッフロール"), when: { manual: true }, leave: fade(0.5),
          elements: [
            element({
              ...KANJI, name: t("osdEd.name.roll", "名前の列"), x: 50, y: 50, align: "center", valign: "center", width: 1.4, height: 1.4, line_spacing: 6, scroll: "up", scroll_speed: 12, scroll_repeat: false,
              content: text(t("osdEd.sample.roll", "出演\n\n山田 太郎\n鈴木 花子\n\n撮影\n\n佐藤 次郎\n\n製作・著作\n\nRARVS")),
            }),
          ],
        }),
    },
  ];
}

/** 動作を画面に出すページ。どれか 1 つだけが出る */
function states(t: Namer, look: Partial<OsdElement>, label: Record<OsdTransport, string>, hold: Partial<Record<OsdTransport, number>>): OsdPage[] {
  const names: Record<OsdTransport, string> = {
    loading: t("osdEd.transport.loading", "装填中"),
    play: t("osdEd.transport.play", "再生"),
    cue: t("osdEd.transport.cue", "早送り"),
    review: t("osdEd.transport.review", "巻き戻し"),
    still: t("osdEd.transport.still", "一時停止"),
    stop: t("osdEd.transport.stop", "停止"),
  };
  return (Object.keys(label) as OsdTransport[]).map((k) =>
    page({
      id: k, name: names[k], when: { transport: [k] }, group: 1, hold: hold[k] ?? 0,
      elements: [element({ ...look, name: t("osdEd.name.state", "再生の状態"), stage: "composite", content: text(label[k]) })],
    }),
  );
}

const cctv = (t: Namer) => `-- ${t("osdEd.sample.cctv", "5 秒ごとに次のカメラへ切り替える")}
local names = { "ENTRANCE", "HALL", "PARKING", "BACK DOOR" }
local seconds = 5

function update(s)
  local n = math.floor(s.time / seconds) % #names + 1
  set("cam", string.format("CAM %d", n))
  set("place", names[n])
  -- ${t("osdEd.sample.cctvSwitch", "切り替えた直後だけ、大きく番号を出す")}
  if s.time % seconds < 1 then show("switch") else hide("switch") end
end
`;

const subtitles = (t: Namer) => `-- ${t("osdEd.sample.subtitles", "映像の中の時刻に合わせて字幕を出す")}
-- ${t("osdEd.sample.subtitlesRow", "{ 始まり [秒], 終わり [秒], 文字 }")}
local lines = {
  { 2, 5, "${t("osdEd.sample.line1", "最初の字幕")}" },
  { 6, 10, "${t("osdEd.sample.line2", "次の字幕\\n2 行にもできる")}" },
  { 12, 15, "${t("osdEd.sample.line3", "行を足せば、いくつでも出せる")}" },
}

function update(s)
  local now
  for _, line in ipairs(lines) do
    if s.position >= line[1] and s.position < line[2] then now = line[3] end
  end
  -- ${t("osdEd.sample.keepLine", "出ていないあいだも文字は残し、消える途中で空にならないようにする")}
  if now then set("line", now); show("subtitle") else hide("subtitle") end
end
`;

const levels = (t: Namer) => `-- ${t("osdEd.sample.levels", "音が続いているあいだ ON AIR、5 秒静かなら NO AUDIO を出す")}
local quiet = 0
local before = 0

function update(s)
  local dt = s.time - before
  before = s.time
  if math.max(s.audio_left, s.audio_right) > 0.02 then quiet = 0 else quiet = quiet + dt end
  if quiet < 5 then show("onair"); hide("silent") else hide("onair"); show("silent") end
end
`;

/** 漢字を出すデッキの表示。どの言語でもこのまま出す */
const DECK_JA = {
  states: { loading: "装填中", play: "再生", cue: "早送り", review: "巻戻し", still: "静止", stop: "停止" },
  tracking: "自動トラッキング調整中",
};

export function programs(t: Namer): Entry<OsdProgram>[] {
  const counter = (over: Partial<OsdElement> = {}) =>
    element({ name: t("osdEd.name.counter", "カウンタ"), stage: "composite", x: 92, y: 90, align: "end", valign: "end", content: text("{hh:1}:{mm}:{ss}"), ...over });
  const presets = (...keys: string[]) => pagePresets(t).filter((p) => keys.includes(p.key)).map((p) => p.build());
  const tracking = (label: string, look: Partial<OsdElement> = {}) =>
    page({
      id: "tracking", name: t("osdEd.name.tracking", "トラッキング"), when: { tracking: true },
      elements: [element({ name: t("osdEd.name.tracking", "トラッキング"), stage: "composite", x: 50, y: 78, align: "center", ...look, content: text(label) })],
    });
  return [
    {
      key: "osdEd.program.deck", ja: "据え置きデッキ (動作で切り替え)",
      build: () =>
        program({
          pages: [
            ...states(
              t,
              { x: 8, y: 10, size: 3 },
              { loading: "▲ LOADING", play: "PLAY ▶", cue: "FF ▶▶", review: "REW ◀◀", still: "PAUSE ⏸", stop: "STOP ■" },
              { play: 4 },
            ),
            page({
              id: "counter", name: t("osdEd.name.counter", "カウンタ"), when: { transport: ["play", "cue", "review", "still"] },
              elements: [counter(), element({ name: t("osdEd.name.speed", "テープ速度"), stage: "composite", x: 8, y: 90, valign: "end", color: "#99ccff", content: text("SP") })],
            }),
            tracking("AUTO TRACKING"),
          ],
        }),
    },
    {
      key: "osdEd.program.deckKanji", ja: "据え置きデッキ (漢字、動作で切り替え)",
      build: () =>
        program({
          pages: [
            ...states(
              t,
              { font: "jiskan16", smoothing: "none", x: 90, y: 10, align: "end", height: 1.3, letter_spacing: 3 },
              DECK_JA.states,
              { play: 5 },
            ),
            page({ id: "counter", name: t("osdEd.name.counter", "カウンタ"), when: { transport: ["cue", "review", "still"] }, elements: [counter()] }),
            tracking(DECK_JA.tracking, { font: "jiskan16", smoothing: "none" }),
          ],
        }),
    },
    {
      key: "osdEd.program.camcorder", ja: "ビデオカメラの撮影 (待機と録画)",
      build: () => {
        const icon = { size: 1, width: 1.45, height: 1.45, edge_width: 0 };
        return program({
          graphics: [battery(t("osdEd.name.battery", "バッテリー"))],
          elements: [
            element({ ...icon, name: t("osdEd.name.battery", "バッテリー"), x: 10, y: 10, blink_hz: 1, blink_when: "battery_low", content: graphicUse("battery", { drive: "battery" }) }),
            element({ name: t("osdEd.name.date", "日付"), x: 10, y: 90, valign: "end", content: text("{ampm} {h12}:{m}\n{MON}.{D} {Y}") }),
          ],
          pages: [
            page({
              id: "standby", name: t("osdEd.name.standby", "待機"), when: { recording: false }, group: 1,
              elements: [element({ name: t("osdEd.name.standby", "待機"), x: 90, y: 10, align: "end", color: "#40e040", content: text("STBY") })],
            }),
            page({
              id: "rec", name: t("osdEd.name.rec", "録画中"), when: { recording: true }, group: 1,
              elements: [
                element({ name: t("osdEd.name.rec", "録画中"), x: 90, y: 10, align: "end", color: "#ff3030", blink_hz: 0.5, blink_duty: 0.7, content: text("●REC") }),
                element({ name: t("osdEd.name.level", "レベルメーター"), x: 90, y: 90, align: "end", valign: "end", content: meter() }),
              ],
            }),
            page({
              id: "tape_low", name: t("osdEd.name.tapeLow", "テープ残りわずか"), when: { tape_low: true },
              elements: [element({ name: t("osdEd.name.remain", "テープの残り"), x: 50, y: 20, align: "center", color: "#ffd84a", blink_hz: 1, content: text("TAPE END {remain_min}min") })],
            }),
            page({
              id: "battery_low", name: t("osdEd.name.batteryLow", "電池残りわずか"), when: { battery_low: true },
              elements: [element({ name: t("osdEd.name.battery", "バッテリー"), x: 50, y: 27, align: "center", color: "#ff6040", blink_hz: 1, content: text("LOW BATTERY") })],
            }),
          ],
        });
      },
    },
    {
      key: "osdEd.program.broadcast", ja: "放送のテロップ (時計・名前・速報・流れる文字)",
      build: () => program({ clock: "wall", pages: presets("osdEd.page.clock", "osdEd.page.super", "osdEd.page.crawl", "osdEd.page.flash") }),
    },
    {
      key: "osdEd.program.titles", ja: "番組の題名とスタッフロール",
      build: () =>
        program({
          pages: [
            page({
              id: "opening", name: t("osdEd.name.opening", "題名"), when: { from: 1, to: 7 }, enter: fade(1), leave: fade(1),
              elements: [
                element({ ...KANJI, name: t("osdEd.name.opening", "題名"), x: 50, y: 46, align: "center", valign: "center", size: 3, letter_spacing: 4, shadow: "#000000c0", content: text(t("osdEd.sample.opening", "夏の記録")) }),
                element({ name: t("osdEd.name.date", "日付"), x: 50, y: 62, align: "center", content: text("{Y}") }),
              ],
            }),
            ...presets("osdEd.page.roll"),
          ],
        }),
    },
    {
      key: "osdEd.program.cctv", ja: "防犯カメラの切り替え (Lua)",
      build: () =>
        program({
          clock: "wall",
          script: cctv(t),
          elements: [
            element({ name: t("osdEd.name.camera", "カメラ"), x: 8, y: 9, content: text("{var:cam}  {var:place}") }),
            element({ name: t("osdEd.name.time", "時刻"), x: 92, y: 91, align: "end", valign: "end", content: text("{Y}-{M}-{D} {time}") }),
          ],
          pages: [
            page({
              id: "switch", name: t("osdEd.name.switch", "切り替えの表示"), when: { manual: true },
              elements: [element({ name: t("osdEd.name.camera", "カメラ"), x: 50, y: 50, align: "center", valign: "center", size: 4, content: text("{var:cam}") })],
            }),
          ],
        }),
    },
    {
      key: "osdEd.program.subtitles", ja: "時刻に合わせた字幕 (Lua)",
      build: () =>
        program({
          script: subtitles(t),
          pages: [
            page({
              id: "subtitle", name: t("osdEd.name.subtitle", "字幕"), when: { manual: true }, enter: fade(0.2), leave: fade(0.2),
              elements: [element({ ...KANJI, name: t("osdEd.name.subtitle", "字幕"), x: 50, y: 90, align: "center", valign: "end", width: 1.5, height: 1.5, content: text("{var:line}") })],
            }),
          ],
        }),
    },
    {
      key: "osdEd.program.levels", ja: "音に反応する表示 (Lua)",
      build: () =>
        program({
          script: levels(t),
          elements: [element({ name: t("osdEd.name.level", "レベルメーター"), x: 10, y: 90, valign: "end", content: meter() })],
          pages: [
            page({
              id: "onair", name: "ON AIR", when: { manual: true }, enter: fade(0.2), leave: fade(0.2),
              elements: [element({ name: "ON AIR", x: 90, y: 10, align: "end", bg: "#c01818", bg_pad: 6, edge: "", content: text("ON AIR") })],
            }),
            page({
              id: "silent", name: t("osdEd.name.silent", "無音"), when: { manual: true },
              elements: [element({ name: t("osdEd.name.silent", "無音"), x: 90, y: 10, align: "end", color: "#ffd84a", blink_hz: 1, content: text("NO AUDIO") })],
            }),
          ],
        }),
    },
  ];
}
