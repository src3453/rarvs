// ビデオカセット。1 単位 = 10 cm で、実物の 187 × 25 × 103 mm に合わせてある。
//
// 座標は横が X、厚みが Y、奥行きが Z。背ラベルは +Z、テープの出る口は -Z の側にある。
import * as THREE from "three";
import type { Card } from "./link.ts";
import { HAND, PRINT, canvas, fit, hash, random } from "./textures.ts";
import { length } from "./words.ts";

export const TAPE = { w: 1.87, h: 0.25, d: 1.03 };
/** リールの中心 (左右) と、奥行き方向の位置 */
export const HUB = { x: 0.46, z: 0.04 };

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
const INKS = ["#1c2740", "#26221e", "#7c1f1b", "#1d3f34"];

function look(c: Card): Look {
  const r = random(hash(c.id));
  const [band, band2] = BANDS[Math.floor(r() * BANDS.length)];
  // 古いテープほどラベルが焼けている
  const age = Math.min(1, Math.max(0, (new Date().getFullYear() - c.year) / 38));
  const paper = `rgb(${242 - 18 * age}, ${239 - 30 * age}, ${230 - 66 * age})`;
  return { band, band2, paper, ink: INKS[Math.floor(r() * INKS.length)] };
}

const CJK = /[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]/;

/** 背ラベル。横が長い向きに描き、日本語の題は棚に立てたときに縦書きになるように回して置く */
function drawSpine(card: Card): THREE.CanvasTexture {
  return canvas(1024, 128, (g, w, h) => {
    const l = look(card);
    g.fillStyle = l.paper;
    g.fillRect(0, 0, w, h);
    g.fillStyle = l.band;
    g.fillRect(0, 0, 62, h);
    g.fillStyle = l.band2;
    g.fillRect(62, 0, 16, h);
    g.fillRect(w - 26, 0, 26, h);
    g.save();
    g.translate(32, h / 2);
    g.fillStyle = l.paper;
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.font = `bold 40px ${PRINT}`;
    g.rotate(-Math.PI / 2);
    g.fillText(card.seconds && card.seconds > 7500 ? "EP" : "SP", 0, 2);
    g.restore();

    g.fillStyle = l.ink;
    g.textBaseline = "middle";
    const room = w - 26 - 78 - 170;
    if (CJK.test(card.title)) {
      const chars = [...card.title];
      const size = Math.min(84, Math.max(40, room / Math.max(1, chars.length)));
      const shown = chars.length * size > room ? [...chars.slice(0, Math.floor(room / size) - 1), "…"] : chars;
      g.textAlign = "center";
      g.font = `${size * 0.98}px ${HAND}`;
      shown.forEach((c, i) => {
        g.save();
        g.translate(104 + size * (i + 0.5), h / 2);
        // 長音やかっこは、縦書きでは寝かせる (= 回さない)
        if (!/[ー〜…‥「」『』（）()\-]/.test(c)) g.rotate(-Math.PI / 2);
        g.fillText(c, 0, 0);
        g.restore();
      });
    } else if (card.title) {
      g.textAlign = "left";
      fit(g, card.title, 104, h / 2 + 4, room, 78, HAND, 0.5);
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
    g.fillText("HIGH GRADE  T-120", w - 22, 30);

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
    g.font = `62px ${HAND}`;
    let head = title;
    while (g.measureText(head).width > room && head.length > 1) head = head.slice(0, -1);
    const rest = title.slice(head.length);
    g.fillText(head, left, 176);
    if (rest) fit(g, rest, left, 262, room, 62, HAND, 0.5);
    if (writing !== null) {
      const x = left + (rest ? Math.min(room, g.measureText(rest).width) : g.measureText(head).width) + 6;
      g.fillRect(x, rest ? 212 : 126, 4, 54);
    }
    fit(g, card.note, 34, 348, w - 70, 46, HAND);
    g.font = `42px ${HAND}`;
    g.fillText(`${card.year}年`, 34, 434);
    if (card.seconds) g.fillText(length(card.seconds), 270, 434);
    if (card.plays) g.fillText(`${card.plays}回`, 520, 434);
    g.globalAlpha = 0.5;
    g.font = `20px ${PRINT}`;
    g.fillText("BE KIND, REWIND", 34, 520);
  });
}

const shellMaterial = new THREE.MeshStandardMaterial({ color: "#17181a", roughness: 0.62 });

/** 棚に立てておく、軽い作りのカセット */
export class SpineTape {
  readonly mesh: THREE.Mesh;
  private label: THREE.MeshStandardMaterial;

  constructor(public card: Card) {
    this.label = new THREE.MeshStandardMaterial({ roughness: 0.85, map: drawSpine(card) });
    this.mesh = new THREE.Mesh(SpineTape.shape, [shellMaterial, this.label]);
    this.mesh.castShadow = this.mesh.receiveShadow = true;
  }

  /** 本体の箱と、背の面だけ一回り小さいラベル */
  private static shape = (() => {
    const box = new THREE.BoxGeometry(TAPE.w, TAPE.h - 0.012, TAPE.d);
    const label = new THREE.PlaneGeometry(TAPE.w * 0.80, TAPE.h * 0.76).translate(0, 0, TAPE.d / 2 + 0.002);
    const merged = new THREE.BufferGeometry();
    const n = box.attributes.position.count;
    for (const k of ["position", "normal", "uv"]) {
      const a = box.attributes[k].array, b = label.attributes[k].array;
      const all = new Float32Array(a.length + b.length);
      all.set(a);
      all.set(b, a.length);
      merged.setAttribute(k, new THREE.BufferAttribute(all, box.attributes[k].itemSize));
    }
    const i = [...box.index!.array], j = [...label.index!.array].map((v) => v + n);
    merged.setIndex([...i, ...j]);
    merged.addGroup(0, i.length, 0);
    merged.addGroup(i.length, j.length, 1);
    return merged;
  })();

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
  readonly group = new THREE.Group();
  card: Card | null = null;
  private spine = new THREE.MeshStandardMaterial({ roughness: 0.85 });
  private face = new THREE.MeshStandardMaterial({ roughness: 0.85 });
  private photo: HTMLImageElement | null = null;
  private reels: { hub: THREE.Group; pack: THREE.Mesh }[] = [];
  private flap: THREE.Mesh;
  /** 上面のラベル (書き直せる場所) */
  readonly label: THREE.Mesh;

  constructor() {
    const { w, h, d } = TAPE;
    const shell = shellMaterial;
    const add = (m: THREE.Mesh) => {
      m.castShadow = m.receiveShadow = true;
      this.group.add(m);
      return m;
    };
    // 上の殻: リールの見える窓を 2 つ開ける
    const top = new THREE.Shape();
    top.moveTo(-w / 2, -d / 2).lineTo(w / 2, -d / 2).lineTo(w / 2, d / 2).lineTo(-w / 2, d / 2).closePath();
    for (const s of [-1, 1]) {
      const hole = new THREE.Path();
      const [a, b] = [s * 0.43, s * 0.84].sort((p, q) => p - q);
      hole.moveTo(a, -0.27).lineTo(b, -0.27).lineTo(b, 0.19).lineTo(a, 0.19).closePath();
      top.holes.push(hole);
    }
    const lid = new THREE.ExtrudeGeometry(top, { depth: 0.03, bevelEnabled: true, bevelSize: 0.008, bevelThickness: 0.008, bevelSegments: 1 });
    lid.rotateX(-Math.PI / 2).translate(0, h / 2 - 0.038, 0);
    add(new THREE.Mesh(lid, shell));
    add(new THREE.Mesh(new THREE.BoxGeometry(w, 0.03, d).translate(0, -h / 2 + 0.015, 0), shell));
    add(new THREE.Mesh(new THREE.BoxGeometry(w, h - 0.04, 0.04).translate(0, 0, d / 2 - 0.02), shell));
    for (const s of [-1, 1]) add(new THREE.Mesh(new THREE.BoxGeometry(0.04, h - 0.04, d - 0.04).translate(s * (w / 2 - 0.02), 0, 0), shell));

    const glass = new THREE.MeshStandardMaterial({ color: "#8a9498", transparent: true, opacity: 0.10, roughness: 0.2, depthWrite: false });
    for (const s of [-1, 1]) this.group.add(new THREE.Mesh(new THREE.PlaneGeometry(0.42, 0.47).rotateX(-Math.PI / 2).translate(s * 0.635, h / 2 - 0.022, 0.04), glass));

    // 前のふた (デッキの中では跳ね上がる)
    const flap = new THREE.BoxGeometry(w - 0.01, h - 0.02, 0.028).translate(0, -(h - 0.02) / 2, 0);
    this.flap = add(new THREE.Mesh(flap, shell));
    this.flap.position.set(0, h / 2 - 0.01, -d / 2 + 0.014);

    const white = new THREE.MeshStandardMaterial({ color: "#d9d6cc", roughness: 0.5 });
    const tape = new THREE.MeshStandardMaterial({ color: "#3a241a", roughness: 0.42, metalness: 0.1 });
    for (const s of [-1, 1]) {
      const hub = new THREE.Group();
      hub.position.set(s * HUB.x, -0.005, HUB.z);
      hub.add(new THREE.Mesh(new THREE.CylinderGeometry(0.13, 0.13, 0.15, 28), white));
      for (let i = 0; i < 6; i++) {
        const tooth = new THREE.Mesh(new THREE.BoxGeometry(0.05, 0.152, 0.03), tape);
        tooth.rotation.y = (i * Math.PI) / 3;
        tooth.position.set(Math.cos((i * Math.PI) / 3) * 0.10, 0.004, -Math.sin((i * Math.PI) / 3) * 0.10);
        hub.add(tooth);
      }
      const pack = new THREE.Mesh(new THREE.CylinderGeometry(1, 1, 0.127, 64), tape);
      hub.add(pack);
      this.group.add(hub);
      this.reels.push({ hub, pack });
    }

    this.label = new THREE.Mesh(new THREE.PlaneGeometry(0.80, 0.59).rotateX(-Math.PI / 2).translate(0, h / 2 + 0.003, 0.10), this.face);
    this.group.add(this.label);
    this.group.add(new THREE.Mesh(new THREE.PlaneGeometry(w * 0.80, h * 0.76).translate(0, 0, d / 2 + 0.002), this.spine));
    this.wind(0, 1);
  }

  show(card: Card): void {
    const same = this.card?.id === card.id;
    this.card = card;
    if (!same) {
      this.photo = null;
      if (card.photo) {
        const img = new Image();
        img.onload = () => {
          if (this.card?.id !== card.id) return;
          this.photo = img;
          this.paint(null);
        };
        img.src = `/photo/${card.id}`;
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
