// 壁に留めた、電器店のチラシ。いま置いていない 2 台のテレビが上下に載っていて、触ったほうに取り替わる。
import * as THREE from "three/webgpu";
import { TV_KINDS, type TvKind } from "./link.ts";
import { models } from "./model.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const W = 512, H = 724;

const GOODS: Record<TvKind, { ink: string; name: () => string; line: () => string; size: () => string; swap: () => string }> = {
  crt: {
    ink: "#a3352a",
    name: () => say("ブラウン管テレビ", "CRT TV"),
    line: () => say("深い黒。走査線の味。", "Deep blacks, real scanlines."),
    size: () => say("20 型", "20 inch"),
    swap: () => say("ブラウン管テレビに取り替える", "Switch to the CRT TV"),
  },
  lcd: {
    ink: "#1f4f8f",
    name: () => say("液晶テレビ", "LCD TV"),
    line: () => say("薄い。場所を取らない。", "Slim. Saves space."),
    size: () => say("20 型", "20 inch"),
    swap: () => say("液晶テレビに取り替える", "Switch to the LCD TV"),
  },
  wide: {
    ink: "#2d6a4a",
    name: () => say("ワイド液晶テレビ", "Wide LCD TV"),
    line: () => say("16:9 の HD パネル。", "16:9 HD panel."),
    size: () => say("23V 型", "23 inch"),
    swap: () => say("ワイド液晶テレビに取り替える", "Switch to the wide LCD TV"),
  },
};

/** 1 台ぶんの広告を、`y` から下の半分に描く */
function advert(g: CanvasRenderingContext2D, kind: TvKind, y: number): void {
  const goods = GOODS[kind];
  g.save();
  g.translate(0, y);
  const box = (x: number, y: number, w: number, h: number, r: number, color: string | CanvasGradient) => {
    g.fillStyle = color;
    g.beginPath();
    g.roundRect(x, y, w, h, r);
    g.fill();
  };
  const line = (text: string, x: number, y: number, size: number, color: string, width: number) => {
    g.fillStyle = color;
    g.font = `bold ${size}px ${PRINT}`;
    g.fillText(text, x, y, width);
  };
  box(0, 0, W, 84, 0, goods.ink);
  g.textAlign = "center";
  line(goods.name(), W / 2, 60, 52, "#f6f3e8", W - 40);
  line(goods.line(), W / 2, 122, 27, "#2b2a28", W - 40);
  box(352, 262, 144, 66, 8, goods.ink);
  line(goods.size(), 424, 309, 38, "#f6f3e8", 128);

  // テレビの絵。中心は x = 180
  let screen: [number, number, number, number];
  if (kind === "crt") {
    box(72, 142, 216, 200, 9, "#2a2b2f");
    for (let i = 0; i < 5; i++) box(110 + i * 30, 314, 18, 8, 3, "#5a5c62");
    screen = [96, 158, 168, 128];
  } else {
    const wide = kind === "wide", half = wide ? 126 : 102;
    box(168, 300, 24, 26, 2, "#3a3b3f");
    g.strokeStyle = "#8c9095";
    g.lineWidth = 9;
    g.lineCap = "round";
    g.beginPath();
    g.moveTo(180 - half * 0.7, 340), g.quadraticCurveTo(180, 306, 180 + half * 0.7, 340);
    g.stroke();
    box(180 - half, 142, half * 2, wide ? 148 : 160, 5, "#b4b7bc");
    box(180 - half - 2, wide ? 286 : 296, half * 2 + 4, wide ? 30 : 22, 4, "#8f9399");
    screen = wide ? [68, 152, 224, 126] : [90, 152, 180, 135];
    box(screen[0] - 6, screen[1] - 5, screen[2] + 12, screen[3] + 10, 2, "#17181b");
  }
  const [x, top, w, h] = screen;
  const sky = g.createLinearGradient(0, top, 0, top + h);
  sky.addColorStop(0, "#3f7fc4"), sky.addColorStop(0.62, "#cfe3ee"), sky.addColorStop(0.63, "#4d8a4a"), sky.addColorStop(1, "#2f6a36");
  box(x, top, w, h, kind === "crt" ? 11 : 1, sky);
  g.restore();
}

const others = (kind: TvKind) => TV_KINDS.filter((k) => k !== kind);

const sheet = (kind: TvKind) =>
  canvas(W, H, (g) => {
    g.fillStyle = "#e9e6da";
    g.fillRect(0, 0, W, H);
    others(kind).forEach((k, i) => advert(g, k, (i * H) / 2));
  });

export class Flyer {
  readonly group = models.flyer.group;
  private sheets = { crt: sheet("crt"), lcd: sheet("lcd"), wide: sheet("wide") };
  private material = new THREE.MeshStandardMaterial({ map: this.sheets.crt, roughness: 0.6 });
  /** 載っている 2 台。上から順 */
  private offers = others("crt");

  constructor(order: (kind: TvKind) => void) {
    for (const i of [0, 1])
      touchable(models.flyer.dress(`offer_${i + 1}`, this.material), {
        hint: () => GOODS[this.offers[i]].swap(),
        click: () => order(this.offers[i]),
      });
  }

  /** いま置いてあるテレビを伝える */
  set(kind: TvKind): void {
    this.offers = others(kind);
    this.material.map = this.sheets[kind];
  }
}
