// ビデオカセット。1 単位 = 10 cm で、実物の 187 × 25 × 103 mm に合わせてある。
//
// 座標は横が X、厚みが Y、奥行きが Z。背ラベルは +Z、テープの出る口は -Z の側にある。
import * as THREE from "three";
import type { Card } from "./link.ts";
import { models } from "./model.ts";
import { HAND, PRINT, canvas, column, fit, hash, random } from "./textures.ts";
import { length, say, vertical } from "./words.ts";

export const TAPE = { w: 1.87, h: 0.25, d: 1.03 };
interface Look {
  band: string;
  band2: string;
  paper: string;
  ink: string;
}

const BANDS = [
  ["#c8432b", "#e39a2d"], ["#1f5f8b", "#6fb1c9"], ["#2f6b4a", "#a9b84a"], ["#b8860b", "#6b3f1d"],
  ["#2b2f36", "#c8432b"], ["#7a2f3c", "#d98f7a"], ["#30507a", "#c9b458"], ["#4b5b3a", "#d6c08a"],
];
/** S-VHS のテープは、黒っぽい地に金か銀の高級品らしい色にする */
const SUPER_BANDS = [["#14161b", "#c8a24c"], ["#182341", "#c3c9d2"], ["#35121a", "#c8a24c"], ["#14161b", "#c3c9d2"]];
const INKS = ["#1c2740", "#26221e", "#7c1f1b", "#1d3f34"];

function look(c: Card): Look {
  const r = random(hash(c.id));
  const bands = c.format === "svhs" ? SUPER_BANDS : BANDS;
  const [band, band2] = bands[Math.floor(r() * bands.length)];
  // 古いテープほどラベルが焼けている
  const age = Math.min(1, Math.max(0, (new Date().getFullYear() - c.year) / 38));
  const paper = `rgb(${242 - 18 * age}, ${239 - 30 * age}, ${230 - 66 * age})`;
  return { band, band2, paper, ink: INKS[Math.floor(r() * INKS.length)] };
}

/** 背ラベル。横が長い向きに描き、日本語の画面での日本語の題は棚に立てたときに縦書きになるように回して置く */
function drawSpine(card: Card): THREE.CanvasTexture {
  return canvas(1024, 128, (g, w, h) => {
    const l = look(card);
    g.fillStyle = l.paper;
    g.fillRect(0, 0, w, h);
    const svhs = card.format === "svhs";
    // S-VHS は帯を広げて、速さの上に種類を刷る
    const band = svhs ? 100 : 62;
    g.fillStyle = l.band;
    g.fillRect(0, 0, band, h);
    g.fillStyle = l.band2;
    g.fillRect(band, 0, 16, h);
    g.fillRect(w - 26, 0, 26, h);
    g.save();
    g.translate(32, h / 2);
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.rotate(-Math.PI / 2);
    if (svhs) {
      g.fillStyle = l.band2;
      g.font = `italic bold 38px ${PRINT}`;
      g.fillText("S-VHS", 0, 2, h - 12);
      g.translate(0, 40);
    }
    g.fillStyle = l.paper;
    g.font = `bold ${svhs ? 32 : 40}px ${PRINT}`;
    g.fillText(card.speed.toUpperCase(), 0, 2);
    g.restore();

    g.fillStyle = l.ink;
    g.textBaseline = "middle";
    const start = band + 42;
    const room = w - 26 - (band + 16) - 170;
    if (vertical(card.title)) {
      g.save();
      g.translate(start, h / 2);
      g.rotate(-Math.PI / 2);
      column(g, card.title, 92, room, 0.45);
      g.restore();
    } else if (card.title) {
      g.textAlign = "left";
      fit(g, card.title, start, h / 2 + 4, room, say(78, 96), HAND, 0.5);
    }
    g.textAlign = "right";
    g.font = `34px ${HAND}`;
    g.globalAlpha = 0.8;
    if (card.title) g.fillText(`'${String(card.year % 100).padStart(2, "0")}`, w - 44, h / 2 - 26);
    if (card.seconds) g.fillText(length(card.seconds), w - 44, h / 2 + 24);
  });
}

/** 上面のラベル */
function drawFace(card: Card, photo: HTMLImageElement | null, writing: string | null): THREE.CanvasTexture {
  return canvas(760, 560, (g, w, h) => {
    const l = look(card);
    g.fillStyle = l.paper;
    g.fillRect(0, 0, w, h);
    g.fillStyle = l.band;
    g.fillRect(0, 0, w, 54);
    g.fillStyle = l.band2;
    g.fillRect(0, 54, w, 14);
    g.fillStyle = l.paper;
    g.textBaseline = "middle";
    g.textAlign = "left";
    g.font = `bold 32px ${PRINT}`;
    g.fillText("reVHS", 22, 29);
    g.textAlign = "right";
    g.font = `24px ${PRINT}`;
    const svhs = card.format === "svhs";
    g.fillText(svhs ? "SUPER HIGH GRADE  ST-120" : "HIGH GRADE  T-120", w - 22, 30);
    if (svhs) {
      g.fillStyle = l.band;
      g.fillRect(0, 474, w, h - 474);
      g.fillStyle = l.band2;
      g.fillRect(0, 466, w, 8);
      g.font = `italic bold 64px ${PRINT}`;
      g.fillText("S-VHS", w - 26, 520);
    }

    const left = photo ? 262 : 30;
    if (photo) {
      g.drawImage(photo, 22, 96, 220, 165);
      g.strokeStyle = "#0003";
      g.strokeRect(22, 96, 220, 165);
    }
    g.strokeStyle = "#5a5a6a55";
    g.lineWidth = 2;
    for (const y of [190, 276, 362, 448]) {
      g.beginPath();
      g.moveTo(y < 270 ? left : 30, y);
      g.lineTo(w - 30, y);
      g.stroke();
    }
    g.fillStyle = l.ink;
    g.textAlign = "left";
    g.textBaseline = "alphabetic";
    const title = writing ?? card.title;
    // 長い題は 2 行に分ける
    const room = w - 30 - left;
    g.font = `72px ${HAND}`;
    let head = title;
    while (g.measureText(head).width > room && head.length > 1) head = head.slice(0, -1);
    // 英語は、単語の切れ目で分ける
    const space = head.length < title.length && title[head.length] !== " " ? head.lastIndexOf(" ") : -1;
    if (space > 0) head = head.slice(0, space + 1);
    const rest = title.slice(head.length).trimStart();
    g.fillText(head, left, 176);
    if (rest) fit(g, rest, left, 262, room, 72, HAND, 0.5);
    if (writing !== null) {
      const x = left + (rest ? Math.min(room, g.measureText(rest).width) : g.measureText(head).width) + 6;
      g.fillRect(x, rest ? 212 : 126, 4, 54);
    }
    fit(g, card.note, 34, 348, w - 70, 54, HAND);
    g.font = `50px ${HAND}`;
    g.fillText(say(`${card.year}年`, `${card.year}`), 34, 434);
    if (card.seconds) g.fillText(length(card.seconds), 270, 434);
    if (card.plays) g.fillText(say(`${card.plays}回`, card.plays === 1 ? "1 play" : `${card.plays} plays`), 520, 434);
    g.globalAlpha = 0.5;
    if (svhs) g.fillStyle = l.paper;
    g.font = `20px ${PRINT}`;
    g.fillText("BE KIND, REWIND", 34, 520);
  });
}

/** 棚に立てておく、軽い作りのカセット */
export class SpineTape {
  readonly object: THREE.Group;
  private label: THREE.MeshStandardMaterial;

  constructor(public card: Card) {
    this.label = new THREE.MeshStandardMaterial({ roughness: 0.85, map: drawSpine(card) });
    const model = models.tape.copy();
    model.dress("spine", this.label);
    this.object = model.group;
  }

  update(card: Card): void {
    this.card = card;
    this.label.map?.dispose();
    this.label.map = drawSpine(card);
    this.label.needsUpdate = true;
  }

  dispose(): void {
    this.label.map?.dispose();
    this.label.dispose();
  }
}

/** 手に取ったり、デッキの中で回ったりするカセット。窓から中のリールが見える */
export class Cassette {
  readonly group: THREE.Group;
  card: Card | null = null;
  private spine = new THREE.MeshStandardMaterial({ roughness: 0.85 });
  private face = new THREE.MeshStandardMaterial({ roughness: 0.85 });
  private photo: HTMLImageElement | null = null;
  private reels: { hub: THREE.Object3D; pack: THREE.Object3D }[] = [];
  private flap: THREE.Object3D;
  /** 上面のラベル (書き直せる場所) */
  readonly label: THREE.Object3D;

  constructor() {
    const model = models.cassette.copy();
    this.group = model.group;
    // 前のふた (デッキの中では跳ね上がる)
    this.flap = model.part("flap");
    for (const s of ["left", "right"]) this.reels.push({ hub: model.part(`hub_${s}`), pack: model.part(`pack_${s}`) });
    this.label = model.dress("label", this.face);
    model.dress("spine", this.spine);
    this.wind(0, 1);
  }

  show(card: Card): void {
    // 録画したテープは、同じテープのまま中身と写真が変わる
    const same = this.card?.id === card.id && this.card.photo === card.photo && this.card.size === card.size;
    this.card = card;
    if (!same) {
      this.photo = null;
      if (card.photo) {
        const img = new Image();
        img.onload = () => {
          if (this.card?.id !== card.id || this.card.size !== card.size) return;
          this.photo = img;
          this.paint(null);
        };
        img.src = `/photo/${card.id}?${card.size}`;
      }
    }
    this.spine.map?.dispose();
    this.spine.map = drawSpine(card);
    this.spine.needsUpdate = true;
    this.paint(null);
    this.wind(card.wound, card.seconds ?? 3600);
  }

  /** 上面を描き直す。`writing` は書いている途中の題 */
  paint(writing: string | null): void {
    if (!this.card) return;
    this.face.map?.dispose();
    this.face.map = drawFace(this.card, this.photo, writing);
    this.face.needsUpdate = true;
  }

  /** 巻き具合 (0 = 左にすべて) と長さから、左右の巻き径を決める */
  wind(wound: number, seconds: number): void {
    // 断面積はテープの長さに比例する。2 時間で窓いっぱいになる
    const full = 0.40 ** 2 - 0.13 ** 2;
    const amount = full * Math.min(1, 0.12 + 0.88 * Math.min(1, seconds / 7200));
    this.radii = [1 - wound, wound].map((k) => Math.sqrt(0.13 ** 2 + amount * k) + 0.001) as [number, number];
    this.reels.forEach((r, i) => r.pack.scale.set(this.radii[i], 1, this.radii[i]));
  }

  radii: [number, number] = [0.4, 0.13];

  /** `distance` [10 cm] だけテープを送る。細いほうのリールほど速く回る */
  turn(distance: number): void {
    this.reels.forEach((r, i) => (r.hub.rotation.y += Math.min(1.1, Math.max(-1.1, distance / this.radii[i]))));
  }

  /** 前のふたの開き (0..1) */
  open(k: number): void {
    this.flap.rotation.x = -k * 1.5;
  }
}
