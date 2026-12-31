// 壁に留めた、電器店のチラシ。いま置いていないほうのテレビが載っていて、触ると取り替わる。
import * as THREE from "three/webgpu";
import type { TvKind } from "./link.ts";
import { models } from "./model.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const W = 512, H = 724;

function sheet(kind: TvKind): THREE.CanvasTexture {
  return canvas(W, H, (g) => {
    const lcd = kind === "lcd";
    const ink = lcd ? "#1f4f8f" : "#a3352a";
    g.fillStyle = "#e9e6da";
    g.fillRect(0, 0, W, H);
    g.fillStyle = ink;
    g.fillRect(0, 0, W, 132);
    g.fillRect(0, H - 92, W, 92);
    g.textAlign = "center";
    const line = (text: string, y: number, size: number, color: string) => {
      g.fillStyle = color;
      g.font = `bold ${size}px ${PRINT}`;
      g.fillText(text, W / 2, y, W - 48);
    };
    line(lcd ? say("液晶テレビ", "LCD TV") : say("ブラウン管テレビ", "CRT TV"), 92, 68, "#f6f3e8");
    line(lcd ? say("薄い。場所を取らない。", "Slim. Saves space.") : say("深い黒。走査線の味。", "Deep blacks, real scanlines."), 196, 34, "#2b2a28");
    line(say("20 型", "20 inch"), H - 30, 48, "#f6f3e8");

    const box = (x: number, y: number, w: number, h: number, r: number, color: string) => {
      g.fillStyle = color;
      g.beginPath();
      g.roundRect(x, y, w, h, r);
      g.fill();
    };
    if (lcd) {
      box(236, 520, 40, 36, 4, "#3a3b3f");
      g.fillStyle = "#8c9095";
      g.beginPath();
      g.moveTo(196, 548), g.lineTo(316, 548), g.lineTo(386, 588), g.lineTo(340, 588), g.lineTo(292, 566), g.lineTo(220, 566), g.lineTo(172, 588), g.lineTo(126, 588);
      g.fill();
      box(94, 246, 324, 246, 8, "#b4b7bc");
      box(90, 484, 332, 40, 6, "#8f9399");
      box(112, 262, 288, 214, 3, "#17181b");
    } else {
      box(84, 240, 344, 330, 14, "#2a2b2f");
      box(116, 262, 280, 216, 26, "#101312");
      for (let i = 0; i < 5; i++) box(150 + i * 46, 510, 28, 14, 4, "#5a5c62");
    }
    const [x, y, w, h] = lcd ? [120, 270, 272, 198] : [130, 274, 252, 192];
    const sky = g.createLinearGradient(0, y, 0, y + h);
    sky.addColorStop(0, "#3f7fc4"), sky.addColorStop(0.62, "#cfe3ee"), sky.addColorStop(0.63, "#4d8a4a"), sky.addColorStop(1, "#2f6a36");
    g.fillStyle = sky;
    g.beginPath();
    g.roundRect(x, y, w, h, lcd ? 1 : 18);
    g.fill();
  });
}

export class Flyer {
  readonly group = models.flyer.group;
  private sheets = { crt: sheet("crt"), lcd: sheet("lcd") };
  private material = new THREE.MeshStandardMaterial({ map: this.sheets.lcd, roughness: 0.6 });
  /** 載っているテレビ */
  private offer: TvKind = "lcd";

  constructor(order: (kind: TvKind) => void) {
    models.flyer.dress("flyer", this.material);
    touchable(this.group, {
      hint: () => (this.offer === "lcd" ? say("液晶テレビに取り替える", "Switch to the LCD TV") : say("ブラウン管テレビに取り替える", "Switch to the CRT TV")),
      click: () => order(this.offer),
    });
  }

  /** いま置いてあるテレビを伝える */
  set(kind: TvKind): void {
    this.offer = kind === "lcd" ? "crt" : "lcd";
    this.material.map = this.sheets[this.offer];
  }
}
