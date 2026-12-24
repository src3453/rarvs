// テロップ。昔のテレビ局の文字発生器のように、太い角ゴシックに縁と影を付けて、合成は切り替えかワイプだけにする。
import { BAR2, END, FEATURES, INSERT, INSIDE, MAIN, PLAY, SEARCH, SPEED, T } from "./takes.js";

const UB = '"HGSoeiKakugothicUB","HG創英角ｺﾞｼｯｸUB","HGS創英角ｺﾞｼｯｸUB"', MARU = '"HGMaruGothicMPRO","HG丸ｺﾞｼｯｸM-PRO"', PRE = '"HGSoeiPresenceEB","HGS創英ﾌﾟﾚｾﾞﾝｽEB"';
const smooth = (x) => ((x = Math.min(1, Math.max(0, x))), x * x * (3 - 2 * x));

/**
 * 縁・影付きの 1 行。`runs` は [文字, 色] の並び、`squash` は横の縮み (長体)、`slant` は斜体
 */
function line(g, runs, x, y, size, { font = UB, edge = "#0a1030", shadow = "#000", align = "center", squash = 0.92, slant = 0, weight = 0.17, gap = 0.02, bold = 0 } = {}) {
  g.save();
  g.font = `${size}px ${font}`;
  g.letterSpacing = `${size * gap}px`;
  g.textBaseline = "alphabetic";
  g.textAlign = "left";
  g.lineJoin = "round";
  const list = typeof runs === "string" ? [[runs, "#fff"]] : runs;
  const widths = list.map(([t]) => g.measureText(t).width);
  const total = widths.reduce((a, b) => a + b, 0) * squash;
  g.translate(align === "center" ? x - total / 2 : align === "right" ? x - total : x, y);
  g.transform(squash, 0, -slant, 1, 0, 0);
  const each = (f) => list.reduce((at, [t, c], i) => (f(t, at, c), at + widths[i]), 0);
  const d = size * 0.075;
  g.lineWidth = size * weight;
  g.strokeStyle = g.fillStyle = shadow;
  each((t, at) => (g.strokeText(t, at + d, d), g.fillText(t, at + d, d)));
  g.strokeStyle = edge;
  each((t, at) => g.strokeText(t, at, 0));
  each((t, at, c) => {
    if (Array.isArray(c)) {
      const k = g.createLinearGradient(0, -size * 0.86, 0, size * 0.1);
      c.forEach(([s, v]) => k.addColorStop(s, v));
      g.fillStyle = k;
    } else g.fillStyle = c;
    g.fillText(t, at, 0);
    if (!bold) return;
    // 細い字は、同じ色で縁取って太らせる
    [g.lineWidth, g.strokeStyle] = [size * bold, g.fillStyle];
    g.strokeText(t, at, 0);
  });
  g.restore();
  return total;
}

const YELLOW = "#ffe21f", WHITE = "#ffffff", CYAN = "#6ff0ff", PINK = "#ff8fb8";
const CHROME = [[0, "#ffffff"], [0.42, "#9fc4ff"], [0.5, "#24408f"], [0.56, "#ffd9a0"], [1, "#fffdf2"]];

/** 下に出す 2 段: 見出し (黄) と本文 (白) */
const lower = (head, body, o = {}) => (g, W, H) => {
  if (head) line(g, [[head, o.headColor ?? YELLOW]], 118, H - (o.headUp ?? 236), o.headSize ?? 60, { align: "left", font: MARU, edge: o.edge ?? "#0b1a66", weight: 0.3, bold: 0.055, squash: 0.95 });
  line(g, body, 118, H - (o.up ?? 136), o.size ?? 86, { align: "left", edge: o.edge ?? "#0b1a66", squash: o.squash ?? 0.88 });
};
const STRIPES = ["#e2402c", "#f08a24", "#f4cf3a", "#4fae5a", "#3a78c9"];
function logo(g, x, y, size) {
  const w = line(g, [["re", CHROME], ["VHS", CHROME]], x, y, size, { edge: "#0b1550", squash: 0.98, slant: 0.16, weight: 0.13, gap: -0.02 });
  STRIPES.forEach((c, i) => {
    g.fillStyle = c;
    g.beginPath();
    const yy = y + size * 0.17 + i * size * 0.042;
    g.moveTo(x - w * 0.5 - i * 2, yy);
    g.lineTo(x + w * 0.53 - i * 2, yy);
    g.lineTo(x + w * 0.53 - i * 2 - 4, yy + size * 0.03);
    g.lineTo(x - w * 0.5 - i * 2 - 4, yy + size * 0.03);
    g.fill();
  });
  return w;
}
function glint(g, x, y, k) {
  if (k <= 0 || k >= 1) return;
  const s = Math.sin(k * Math.PI);
  g.save();
  g.translate(x, y);
  g.rotate(k * 0.8);
  g.fillStyle = "#fff";
  for (let i = 0; i < 4; i++) {
    g.rotate(Math.PI / 2);
    g.beginPath();
    g.moveTo(-6 * s, 0);
    g.lineTo(0, -130 * s);
    g.lineTo(6 * s, 0);
    g.fill();
  }
  g.restore();
}

const title = (g, W, H, t) => {
  logo(g, W / 2, H * 0.5, 300);
  line(g, [["ビデオデッキ", YELLOW], ["・", WHITE], ["シミュレーター", YELLOW]], W / 2, H * 0.5 + 190, 78, { squash: 0.9 });
  glint(g, W * 0.5 + 330, H * 0.5 - 205, (t - 0.55) / 0.9);
};

const card = (g, W, H) => {
  const sky = g.createLinearGradient(0, 0, 0, H);
  [[0, "#060a2c"], [0.55, "#23309a"], [0.62, "#e06a8a"], [0.63, "#0a0f3c"], [1, "#04061c"]].forEach(([k, c]) => sky.addColorStop(k, c));
  g.fillStyle = sky;
  g.fillRect(0, 0, W, H);
  g.strokeStyle = "#5fd7ff";
  g.lineWidth = 4;
  const h = H * 0.63;
  for (let i = -14; i <= 14; i++) (g.beginPath(), g.moveTo(W / 2 + i * 40, h), g.lineTo(W / 2 + i * 300, H), g.stroke());
  for (let i = 0; i < 8; i++) (g.beginPath(), g.moveTo(0, h + (H - h) * (i / 8) ** 2), g.lineTo(W, h + (H - h) * (i / 8) ** 2), g.stroke());
  logo(g, W / 2, H * 0.47, 330);
  line(g, [["Built on the RARVS Project", WHITE]], W / 2, H * 0.47 + 215, 62, { squash: 0.86 });
};

// 早送りのノイズバーは画面の決まった高さに出るので、見出しも本文も、その下に置く
const feature = (head, body, o) => [{ from: 0.9, to: BAR2 * SPEED - 0.5, fx: "cut", draw: lower(head, body, { size: 86, headSize: 54, headUp: 120, up: 36, ...o }) }];

export const telops = {
  card: { length: 0.1, items: [{ from: -1, to: 99, fx: "cut", draw: card }] },
  main: {
    length: MAIN + 0.5,
    items: [
      { from: 1.7, to: T.lamp - 0.25, fx: "fade", draw: (g, W, H) => line(g, "夜の部屋で、ビデオを見る。", W / 2, H - 150, 82, { font: PRE, edge: "#101018", squash: 0.92 }) },
      { from: T.lamp, to: T.sweep, fx: "cut", draw: title },
      { from: T.sweep + 0.3, to: T.tv - 0.15, fx: "wipe", draw: lower("見るだけじゃない", [["部屋のもの", CYAN], ["を触って操作", WHITE]], { size: 86 }) },
      { from: T.tv + 2.6, to: T.shelf - 0.15, fx: "wipe", draw: lower("ブラウン管テレビ", [["走査線", CYAN], ["まで、しっかり再現", WHITE]], { size: 80, squash: 0.86 }) },
      { from: T.shelf + 0.2, to: T.hand - 0.1, fx: "wipe", draw: lower("棚には", [["あなたの", WHITE], ["動画ファイル", CYAN]]) },
      { from: T.hand + 0.4, to: T.deck - 0.15, fx: "wipe", draw: lower("手に取って、裏返して", [["１ファイル", CYAN], ["＝テープ１本", WHITE]]) },
      { from: INSERT + 1.3, to: INSIDE - 0.05, fx: "cut", draw: lower("", [["ガチャッ。", YELLOW]], { size: 120 }) },
      { from: INSIDE + 0.25, to: PLAY - 0.15, fx: "wipe", draw: lower("デッキの中のメカも", [["ちゃんと", WHITE], ["動きます", CYAN]]) },
      { from: PLAY + 0.5, to: PLAY + 1.5 * BAR2 - 0.1, fx: "wipe", draw: lower("映像エンジン", [["ＲＡＲＶＳ", YELLOW], ["搭載", WHITE]], { size: 100 }) },
      { from: PLAY + 1.5 * BAR2, to: SEARCH - 0.1, fx: "cut", draw: lower("ビデオの信号と磁気テープを", [["まるごと", WHITE], ["シミュレーション", CYAN]], { size: 80, squash: 0.84 }) },
      { from: SEARCH + 0.2, to: MAIN + 0.5, fx: "cut", draw: lower("早送りすれば", [["ノイズバー", CYAN], ["も出る！", WHITE]]) },
    ],
  },
  damage: { length: BAR2 * SPEED, items: feature("テープの", [["傷み", CYAN], ["も自由自在", WHITE]]) },
  cable: { length: BAR2 * SPEED, items: feature("つなぎ替えれば", [["Ｓ端子", CYAN], ["でくっきり", WHITE]]) },
  wallbox: { length: BAR2 * SPEED, items: feature("カメラもＰＣ画面も", [["外部入力", CYAN], ["でテレビへ", WHITE]]) },
  youtube: { length: BAR2 * SPEED, items: feature("ＵＲＬを書くと", [["YouTube", CYAN], ["が箱で届く", WHITE]]) },
  channels: { length: BAR2 * SPEED, items: feature("アンテナもあります", [["深夜放送", CYAN], ["も受信中", WHITE]]) },
  end: {
    length: END + 2.5,
    items: [
      { from: 0.5, to: 2 * BAR2, fx: "wipe", draw: (g, W, H) => {
        line(g, [["ＧｉｔＨｕｂで", WHITE], ["公開中！", YELLOW]], W / 2, H - 196, 96, { squash: 0.86, edge: "#7a0d1c" });
        line(g, "github.com/src3453/rarvs", W / 2, H - 104, 66, { squash: 0.9, edge: "#0b1a66" });
      } },
      { from: 2 * BAR2 + 0.05, to: END - 0.95, fx: "cut", draw: (g, W, H) => {
        const o = { font: MARU, edge: "#0a0f30", weight: 0.3, bold: 0.045, squash: 0.94 };
        line(g, [["音楽", YELLOW]], W / 2, H - 286, 50, o);
        line(g, "「Airways」 Joseph Sacco", W / 2, H - 222, 52, o);
        line(g, "「Haircomb Disco」 Colorcast", W / 2, H - 158, 52, o);
        line(g, "Free Music Archive ／ CC BY 4.0 （編集あり）", W / 2, H - 94, 44, o);
      } },
    ],
  },
};

let layer = null;
export function drawTelop(g, list, t, W, H) {
  g.clearRect(0, 0, W, H);
  layer ??= new OffscreenCanvas(W, H).getContext("2d");
  for (const it of list.items) {
    if (t < it.from || t >= it.to) continue;
    layer.clearRect(0, 0, W, H);
    it.draw(layer, W, H, t - it.from);
    const a = smooth((t - it.from) / 0.5), b = smooth((it.to - t) / 0.4);
    g.save();
    if (it.fx === "fade") g.globalAlpha = Math.min(a, b);
    if (it.fx === "wipe") {
      // 左から拭き取るように出す
      g.beginPath();
      g.rect(0, 0, W * Math.min(1, (t - it.from) / 0.35), H);
      g.clip();
    }
    g.drawImage(layer.canvas, 0, 0);
    g.restore();
  }
}
export { FEATURES };
