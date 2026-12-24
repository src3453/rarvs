// 絵コンテ。時刻は秒で、どの撮影 (take) も 0 から始まる。`warm` は、写さずに部屋を整えておく時間。
//
// host: デッキ本体に送る操作。cues: 画面側の手の動き。camera: その時刻のカメラ
export const FPS = 60000 / 1001;

/** 曲の小節 [秒]。Airways は 160 BPM、Haircomb Disco は 126.65 BPM */
export const BAR1 = 1.5, BAR2 = (4 * 60) / 126.65;

const DEMO = "reVHS デモテープ";
/** 小道具の棚。題だけのテープ */
export const SHELF = {
  name: "うちの棚",
  folders: ["アニメ", "旅行", "音楽"],
  tapes: [
    ["運動会 一年生", 1991], ["伊豆 家族旅行", 1989], ["深夜映画", 1988], ["天体観測", 1994], ["ピアノ発表会", 1992], ["町内盆踊り", 1987], ["正月 おせち", 1990],
    ["草野球 決勝", 1993], ["北へ 鉄道の旅", 1986], ["釣り名人", 1989], ["お料理メモ", 1995], ["理科の実験", 1992], ["結婚式", 1988], ["お花見", 1994], ["台風中継", 1991],
    ["CM集", 1987], ["音楽番組", 1990], ["最終回!!", 1993], ["怪奇特番", 1989], ["UFO特集", 1988], ["恐竜の世界", 1993], ["宇宙のふしぎ", 1986], ["ゲーム名人", 1990],
    ["卒業式", 1995], ["雪まつり", 1987], ["潮干狩り", 1992], ["昆虫図鑑", 1991], ["名画座 1", 1986], ["名画座 2", 1987], ["名画座 3", 1988], ["落語", 1989], ["将棋入門", 1990],
    ["初日の出", 1996], ["海水浴", 1993], ["子猫", 1994], ["マラソン", 1992], ["紅葉", 1990], ["夏祭り", 1995], ["時代劇", 1987], ["ニュース", 1989], ["クイズ", 1991],
  ],
};
/** 中身のあるテープ: [題, out の中のファイル, 年] */
export const REELS = [[DEMO, "reel.mp4", 1987], ["エンドカード", "card.mp4", 1987]];

const clamp = (x) => Math.min(1, Math.max(0, x));
const ease = (x) => ((x = clamp(x)), x * x * (3 - 2 * x));
const mix = (a, b, k) => (Array.isArray(a) ? a.map((v, i) => v + (b[i] - v) * k) : a + (b - a) * k);
/** `a` 秒から `b` 秒まで、2 つの構図のあいだを動く。`f` は動きの付け方 */
const move = (t, a, b, from, to, f = ease) => {
  const k = f((t - a) / (b - a));
  return { at: mix(from.at, to.at, k), look: mix(from.look, to.look, k), fov: mix(from.fov ?? 36, to.fov ?? 36, k) };
};
const linear = (x) => clamp(x);
const cut = (t, shots) => shots.findLast((s) => t >= s[0])?.[1](t) ?? shots[0][1](t);

// ---- 本編 ----

/** 灯りがつく・部屋を回り込む・テレビ・棚・手元・デッキ・デッキの中・再生 */
export const LAMP = 4.6;
export const T = { lamp: LAMP, sweep: LAMP + 2 * BAR1, tv: LAMP + 5 * BAR1, shelf: LAMP + 9 * BAR1, hand: LAMP + 11 * BAR1, deck: LAMP + 14 * BAR1 };
export const INSERT = T.deck + 0.5;
/** 口に届いてから、絵が出るまで (録ったデッキの動きから測った長さ) */
export const PLAY = INSERT + 3.95;
export const INSIDE = INSERT + 2.0;
export const SEARCH = PLAY + 3 * BAR2;
export const MAIN = PLAY + 4 * BAR2;

const spinAt = (t) => {
  // 正面 → 裏 → 背ラベル → 正面
  const k = ease((t - T.hand - 0.35) / 3.5);
  return [k * Math.PI * 2, Math.sin(k * Math.PI * 2) * 0.45];
};

const main = {
  warm: 4,
  length: MAIN + 0.5,
  host: [
    [-3.5, { t: "browse", path: "$SHELF" }],
    [T.tv + 0.9, { t: "tv", button: "power" }],
    [-3, { t: "tv", button: "power" }], [-2.9, { t: "tv", button: "ch_up" }],
    ...Array.from({ length: 7 }, (_, i) => [-2.8 + i * 0.1, { t: "tv", button: "ch_up" }]),
    [-1.8, { t: "tv", button: "power" }],
    [T.deck - 0.2, { t: "tv", button: "input" }],
    [INSERT + 0.93, { t: "insert", id: `$${DEMO}` }],
    [SEARCH, { t: "deck", button: "ff" }],
  ],
  cues: [
    [LAMP - 0.06, (r) => r.pullCord()],
    [T.tv + 0.86, (r) => r.down("tv", "button_power")],
    [T.tv + 1.02, (r) => r.up("tv", "button_power")],
    [T.shelf + 0.5, (r) => r.hover(DEMO)],
    [T.shelf + 1.9, (r) => (r.hover(null), r.pick(r.card(DEMO), r.spine(DEMO)))],
    [T.hand - 0.35, (r) => r.look()],
    [T.deck - 0.3, (r) => r.relax()],
    [INSERT, (r) => (r.openLid(false), r.insert())],
    [INSIDE - 0.45, (r) => r.openLid(true)],
    [PLAY, (r) => r.openLid(false)],
  ],
  each: (t, r) => t > T.hand - 0.3 && t < T.deck - 0.3 && r.spin.set(...spinAt(t)),
  camera: (t) =>
    cut(t, [
      [-9, (t) => move(t, 0, T.sweep, { at: [1.5, 8.8, 27.5], look: [1.5, 6.9, 0], fov: 38 }, { at: [1.5, 8.3, 24.4], look: [1.5, 6.8, 0], fov: 38 }, linear)],
      [T.sweep, (t) => {
        const k = ease((t - T.sweep) / (T.tv - T.sweep)) * 0.9 + 0.1 * clamp((t - T.sweep) / (T.tv - T.sweep));
        const a = mix(-0.6, 0.55, k);
        return { at: [1.8 + Math.sin(a) * 21, 9.8 - 1.8 * k, 2 + Math.cos(a) * 18.5], look: [mix(0.6, 3.0, k), 6.4, 1.5], fov: 38 };
      }],
      [T.tv, (t) => move(t, T.tv, T.shelf, { at: [-2.4, 7.0, 15.5], look: [-3.2, 6.6, 3], fov: 34 }, { at: [-3.1, 7.6, 10.6], look: [-3.3, 7.35, 4.6], fov: 34 })],
      [T.shelf, (t) => move(t, T.shelf, T.hand + 0.2, { at: [3.4, 9.0, 11.4], look: [4.3, 8.75, 0.9] }, { at: [4.9, 8.95, 9.6], look: [4.7, 8.75, 0.9] })],
      [T.hand, (t) => move(t, T.hand, T.deck, { at: [1.9, 8.0, 17.5], look: [1.9, 7.2, 0], fov: 36 }, { at: [2.4, 8.0, 16.8], look: [2.4, 7.2, 0], fov: 36 }, linear)],
      [T.deck, (t) => move(t, T.deck, INSIDE, { at: [5.2, 7.3, 11.6], look: [3.7, 5.0, 3.4] }, { at: [3.9, 6.5, 9.4], look: [3.5, 4.95, 3.6] })],
      [INSIDE, (t) => move(t, INSIDE, PLAY, { at: [4.6, 9.7, 7.0], look: [3.7, 4.7, 2.75] }, { at: [3.35, 8.9, 5.7], look: [3.3, 4.7, 2.6] }, linear)],
      [PLAY, (t) => move(t, PLAY, MAIN, { at: [-1.6, 7.7, 13.6], look: [-3.0, 7.2, 4.6], fov: 34 }, { at: [-3.2, 7.5, 10.9], look: [-3.3, 7.3, 4.6], fov: 34 }, linear)],
    ]),
};

// ---- 早送りで見せる機能。1 つが 1 小節で、テープの上では SPEED 倍の長さがある ----

export const SPEED = 5;
const FEATURE = BAR2 * SPEED;
/** テープが入って再生中のところから始める */
const playing = [
  [-13.5, { t: "browse", path: "$SHELF" }],
  [-13, { t: "insert", id: `$${DEMO}` }],
  [-12, { t: "tv", button: "power" }],
];
const lit = [[-14.4, (r) => r.pullCord()]];
const press = (from, every, n, button, to = "deck") => Array.from({ length: n }, (_, i) => [from + i * every, { t: to, button }]);

const damage = {
  warm: 15, length: FEATURE,
  host: [...playing, [-1, { t: "deck", button: "enter" }], ...press(-0.8, 0.1, 3, "down"), [-0.4, { t: "deck", button: "enter" }], ...press(0.8, 0.32, 20, "right")],
  cues: [...lit, [-1, (r) => r.toggleRemote()], ...Array.from({ length: 10 }, (_, i) => [[0.8 + i * 0.64, (r) => r.down("remote", "key_deck_right")], [1.1 + i * 0.64, (r) => r.up("remote", "key_deck_right")]]).flat()],
  camera: (t) => move(t, 0, FEATURE, { at: [-2.4, 8.0, 13.6], look: [-2.7, 8.1, 4.6], fov: 37 }, { at: [-2.6, 8.0, 12.4], look: [-2.8, 8.1, 4.6], fov: 37 }, linear),
};
const cable = {
  warm: 15, length: FEATURE,
  host: [...playing, [1.2, { t: "cable", to: null }], [2.88, { t: "cable", to: "s_video" }]],
  cues: [...lit, [1.1, (r) => r.swapCable()]],
  camera: (t) => move(t, 0, FEATURE, { at: [1.8, 7.0, 12.4], look: [-0.3, 4.5, 3.6], fov: 34 }, { at: [0.4, 6.2, 10.4], look: [-0.7, 4.3, 3.6], fov: 34 }),
};
const wallbox = {
  warm: 15, length: FEATURE,
  host: [...playing, [5.6, { t: "wire", on: true }]],
  cues: [...lit, [4.6, (r) => r.moveWire()]],
  camera: (t) => t < 4.2
    ? move(t, 0, 4.2, { at: [1.6, 6.1, 6.6], look: [0.74, 5.4, 0.2] }, { at: [0.74, 5.7, 4.7], look: [0.74, 5.4, 0.2] })
    : move(t, 4.2, FEATURE, { at: [4.6, 6.9, 7.0], look: [0.4, 5.0, 3.7] }, { at: [3.6, 6.4, 6.4], look: [0.2, 4.95, 3.9] }),
};
const URL_TEXT = "https://youtu.be/";
const youtube = {
  warm: 15, length: FEATURE,
  host: playing,
  cues: [...lit, [0.4, (r) => r.writeAddress()], ...[...URL_TEXT].map((_, i) => [1 + i * 0.3, (r) => r.type(URL_TEXT.slice(0, i + 1))])],
  camera: (t) => move(t, 0, 7, { at: [6.4, 7.8, 13.5], look: [8.8, 4.2, 2.6] }, { at: [9.5, 6.9, 7.6], look: [9.9, 3.95, 2.9] }),
};
const channels = {
  warm: 15, length: FEATURE,
  host: [...playing, [-1, { t: "tv", button: "input" }], [-0.9, { t: "tv", button: "input" }], ...press(2.6, 0.18, 3, "ch_up", "tv"), ...press(5.6, 0.18, 4, "ch_up", "tv")],
  cues: lit,
  camera: (t) => move(t, 0, FEATURE, { at: [-6.6, 8.2, 13.2], look: [-3.2, 7.1, 4.4], fov: 34 }, { at: [-4.4, 7.7, 11.4], look: [-3.3, 7.25, 4.6], fov: 34 }, linear),
};

// ---- 終わり ----

export const END = 4 * BAR2;
const end = {
  warm: 15, length: END + 2.5,
  host: [...playing.map(([t, m]) => [t, m.id ? { ...m, id: "$エンドカード" } : m]), [END - 0.75, { t: "tv", button: "power" }]],
  cues: [...lit, [END - 0.8, (r) => r.down("tv", "button_power")], [END - 0.65, (r) => r.up("tv", "button_power")]],
  camera: (t) => move(t, 0, END + 1, { at: [-3.3, 7.55, 10.2], look: [-3.3, 7.3, 4.6], fov: 34 }, { at: [-3.0, 7.7, 12.6], look: [-3.2, 7.0, 4.6], fov: 34 }, linear),
};

export const FEATURES = ["damage", "cable", "wallbox", "youtube", "channels"];
export const takes = { main, damage, cable, wallbox, youtube, channels, end };
