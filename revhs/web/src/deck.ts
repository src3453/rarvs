// ビデオデッキ。蓋を開けると、テープがドラムに巻かれていくところが見える。
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import { Cassette, TAPE } from "./cassette.ts";
import type { DeckButton, DeckState, Link } from "./link.ts";
import { Mechanism } from "./mechanism.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const W = 4.3, H = 0.95, D = 3.4;
/** カセットの口の中心 */
const SLOT = { x: -0.85, y: 0.62 };
/** 収まったときの中心と、口から出ているときの奥行き */
const SEAT = { y: 0.34, z: 0.85 };
const OUT_Z = 1.76;
/** 蓋の開く角度 */
const LID = 1.08;

const GLOW = "#7dffe0";
const VFD = { w: 1024, h: 232 };

export class VideoDeck {
  readonly group = new THREE.Group();
  readonly cassette = new Cassette();
  readonly mechanism = new Mechanism();
  readonly lid = new THREE.Group();
  /** 蓋を開けてあるか。普段は閉じている */
  opened = false;
  private lift = 0;
  state: DeckState | null = null;
  levels: [number, number] = [0, 0];
  private vfd: THREE.CanvasTexture;
  private vfdKey = "";
  private door: THREE.Group;
  private inside: THREE.PointLight;
  private keys: { mesh: THREE.Mesh; z: number; press: number; want: number }[] = [];
  private lamps: Record<string, THREE.MeshStandardMaterial> = {};
  private carriage = 0;
  private threadShown = 0;
  /** カセットを棚や手元から受け取って、デッキの中で動かしている */
  holding = false;

  constructor(link: Link, sfx: (kind: "key" | "relay", at: THREE.Vector3, down: boolean) => void, grain: THREE.Texture) {
    const black = new THREE.MeshStandardMaterial({ color: "#1a1b1d", roughness: 0.5, metalness: 0.25, bumpMap: grain, bumpScale: 0.4 });
    const add = (g: THREE.BufferGeometry, m: THREE.Material | THREE.Material[], x: number, y: number, z: number, to: THREE.Object3D = this.group) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };

    // 箱
    add(new THREE.BoxGeometry(W, 0.08, D), black, 0, 0.09, 0);
    for (const s of [-1, 1]) {
      add(new THREE.BoxGeometry(0.05, H - 0.1, D), black, s * (W / 2 - 0.025), H / 2 + 0.03, 0);
      for (const z of [-1, 1]) add(new THREE.CylinderGeometry(0.16, 0.18, 0.06, 24), black, s * 1.75, 0.03, z * 1.35);
    }
    add(new THREE.BoxGeometry(W, H - 0.1, 0.05), black, 0, H / 2 + 0.03, -D / 2 + 0.025);
    // 天板。奥の辺を軸に開く
    this.lid.position.set(0, H, -D / 2);
    this.group.add(this.lid);
    add(new THREE.BoxGeometry(W, 0.04, D - 0.03), black, 0, 0, (D - 0.03) / 2, this.lid);
    const slot = new THREE.MeshStandardMaterial({ color: "#050506", roughness: 1 });
    for (const x of [-1.2, 1.2]) for (let i = 0; i < 9; i++) add(new THREE.BoxGeometry(1.1, 0.002, 0.035), slot, x, 0.021, 0.3 + i * 0.085, this.lid).castShadow = false;
    // 裏に貼った注意書き
    const caution = canvas(512, 256, (g, w, h) => {
      g.fillStyle = "#e3d9b4";
      g.fillRect(0, 0, w, h);
      g.fillStyle = "#a8321f";
      g.fillRect(0, 0, w, 62);
      g.textBaseline = "middle";
      g.textAlign = "center";
      g.fillStyle = "#f4efe0";
      g.font = `700 36px ${PRINT}`;
      g.fillText(say("注意", "CAUTION"), w / 2, 33);
      g.fillStyle = "#26221c";
      g.font = `500 28px ${PRINT}`;
      say("回転ドラムに\n手を触れないでください。", "Do not touch\nthe rotating drum.").split("\n").forEach((t, i) => g.fillText(t, w / 2, 122 + i * 54));
    });
    add(new THREE.PlaneGeometry(1.0, 0.5).rotateX(Math.PI / 2), new THREE.MeshStandardMaterial({ map: caution, roughness: 0.8 }), -1.15, -0.022, 0.72, this.lid).castShadow = false;

    // 前パネル (カセットの口を開けた形)
    const panel = new THREE.Shape();
    panel.moveTo(-W / 2, 0.06).lineTo(W / 2, 0.06).lineTo(W / 2, H).lineTo(-W / 2, H).closePath();
    const mouth = new THREE.Path();
    const [mx, my] = [1.0, 0.165];
    mouth.moveTo(SLOT.x - mx, SLOT.y - my).lineTo(SLOT.x + mx, SLOT.y - my).lineTo(SLOT.x + mx, SLOT.y + my).lineTo(SLOT.x - mx, SLOT.y + my).closePath();
    panel.holes.push(mouth);
    const front = new THREE.ExtrudeGeometry(panel, { depth: 0.07, bevelEnabled: true, bevelSize: 0.012, bevelThickness: 0.012, bevelSegments: 2 });
    const print = this.printPanel();
    // 印刷を正面いっぱいに貼る
    const uv = front.attributes.uv, pos = front.attributes.position;
    for (let i = 0; i < uv.count; i++) uv.setXY(i, pos.getX(i) / W + 0.5, (pos.getY(i) - 0.06) / (H - 0.06));
    add(front, new THREE.MeshStandardMaterial({ map: print, roughness: 0.42, metalness: 0.35 }), 0, 0, D / 2 - 0.01);

    // 口のふた。カセットに押されて内側へ跳ね上がる
    this.door = new THREE.Group();
    this.door.position.set(SLOT.x, SLOT.y + my, D / 2 + 0.045);
    const flap = new THREE.MeshPhysicalMaterial({ color: "#0d0e10", roughness: 0.18, clearcoat: 0.7 });
    add(new THREE.BoxGeometry(mx * 2 - 0.02, my * 2 - 0.015, 0.025), flap, 0, -my, 0, this.door);
    const mark = canvas(512, 64, (g, w, h) => {
      g.clearRect(0, 0, w, h);
      g.fillStyle = "#9a9da0";
      g.font = `500 32px ${PRINT}`;
      g.textBaseline = "middle";
      g.letterSpacing = "4px";
      g.fillText("reVHS   HQ   4 HEAD Hi-Fi", 6, h / 2);
    });
    add(new THREE.PlaneGeometry(1.0, 0.125), new THREE.MeshStandardMaterial({ map: mark, transparent: true, roughness: 0.5 }), -0.42, -my, 0.014, this.door).castShadow = false;
    this.group.add(this.door);

    // 蛍光表示管
    this.vfd = canvas(VFD.w, VFD.h, (g, w, h) => {
      g.fillStyle = "#020504";
      g.fillRect(0, 0, w, h);
    });
    const tube = new THREE.MeshBasicMaterial({ map: this.vfd, toneMapped: false });
    tube.color.setScalar(1.1);
    add(new THREE.PlaneGeometry(1.62, 0.367), tube, 1.17, SLOT.y, D / 2 + 0.075).castShadow = false;
    const pane = new THREE.MeshPhysicalMaterial({ color: "#000", roughness: 0.06, transparent: true, opacity: 0.12, blending: THREE.AdditiveBlending, depthWrite: false });
    add(new THREE.PlaneGeometry(1.68, 0.40), pane, 1.17, SLOT.y, D / 2 + 0.079).castShadow = false;

    // ボタン。左の端は、映像と音声の端子 (`cable.ts`) のために空けてある
    const key = new THREE.MeshStandardMaterial({ color: "#4a4d51", roughness: 0.42, metalness: 0.3 });
    const silver = new THREE.MeshStandardMaterial({ color: "#a9acae", roughness: 0.3, metalness: 0.85 });
    const button = (id: DeckButton, x: number, y: number, w: number, h: number, name: string, m = key, lamp?: string) => {
      const z = D / 2 + 0.085;
      const b = add(new RoundedBoxGeometry(w, h, 0.10, 3, 0.022), m, x, y, z);
      const e = { mesh: b, z, press: 0, want: 0 };
      this.keys.push(e);
      const at = () => b.getWorldPosition(new THREE.Vector3());
      touchable(b, {
        hint: () => name,
        press: () => {
          e.want = 1;
          sfx("key", at(), true);
          if (id === "power") sfx("relay", at(), true);
          link.deck(id);
        },
        release: () => {
          e.want = 0;
          sfx("key", at(), false);
        },
      });
      if (lamp) {
        const l = new THREE.MeshStandardMaterial({ color: "#111", emissive: lamp, emissiveIntensity: 0 });
        this.lamps[id] = l;
        add(new THREE.BoxGeometry(w * 0.36, 0.012, 0.004), l, 0, h / 2 - 0.035, 0.051, b).castShadow = false;
      }
    };
    button("power", -0.95, 0.235, 0.22, 0.17, say("デッキの電源", "Deck power"), silver, "#ff3018");
    button("eject", -0.65, 0.235, 0.28, 0.17, say("取り出し", "Eject"));
    button("rew", -0.31, 0.235, 0.28, 0.17, say("巻き戻し", "Rewind"));
    button("play", 0.06, 0.245, 0.38, 0.19, say("再生", "Play"), silver, "#40ff70");
    button("ff", 0.43, 0.235, 0.28, 0.17, say("早送り", "Fast forward"));
    button("stop", 0.76, 0.235, 0.28, 0.17, say("停止", "Stop"));
    button("pause", 1.09, 0.235, 0.28, 0.17, say("一時停止", "Pause"), key, "#ffb020");
    button("track_down", 1.40, 0.235, 0.15, 0.13, say("トラッキング −", "Tracking −"));
    button("track_up", 1.57, 0.235, 0.15, 0.13, say("トラッキング +", "Tracking +"));
    button("reset", 1.79, 0.235, 0.15, 0.13, say("カウンタを 0 に", "Counter reset"));
    button("display", 1.99, 0.235, 0.15, 0.13, say("表示の切り替え", "Display"));

    this.mechanism.group.position.set(SLOT.x, SEAT.y, SEAT.z);
    this.group.add(this.mechanism.group);
    // 届く距離を箱の奥行きまでにして、外へ漏らさない
    this.inside = new THREE.PointLight("#ffdcae", 0, 2.35, 1);
    this.inside.position.set(0.28, 0.88, -0.55);
    this.group.add(this.inside);
    this.cassette.group.visible = false;
  }

  private printPanel(): THREE.CanvasTexture {
    return canvas(2048, 424, (g, w, h) => {
      const X = (x: number) => ((x + W / 2) / W) * w;
      const Y = (y: number) => h - ((y - 0.06) / (H - 0.06)) * h;
      g.fillStyle = "#1b1c1f";
      g.fillRect(0, 0, w, h);
      // 横方向のヘアライン
      for (let i = 0; i < 900; i++) {
        g.fillStyle = `rgba(255,255,255,${0.012 * ((i * 7919) % 5)})`;
        g.fillRect(((i * 6101) % w) - 300, (i * 3571) % h, 700, 1);
      }
      g.fillStyle = "#08090a";
      g.fillRect(X(0.32), Y(0.83), X(2.02) - X(0.32), Y(0.41) - Y(0.83));
      g.textAlign = "center";
      g.textBaseline = "middle";
      const label = (t: string, x: number, y: number, size = 20, color = "#b4b7ba") => {
        g.fillStyle = color;
        g.font = `500 ${size}px ${PRINT}`;
        g.fillText(t, X(x), Y(y));
      };
      label("POWER", -0.95, 0.105);
      label("EJECT ▲", -0.65, 0.105);
      label("◀◀ REW", -0.31, 0.105);
      label("PLAY ▶", 0.06, 0.105);
      label("FF ▶▶", 0.43, 0.105);
      label("STOP ■", 0.76, 0.105);
      label("PAUSE ❙❙", 1.09, 0.105);
      label("− TRACKING +", 1.485, 0.125, 17);
      label("RESET", 1.79, 0.125, 17);
      label("DISP", 1.99, 0.125, 17);
      g.textAlign = "left";
      label("RARVS", -2.06, 0.885, 34, "#d5d7d9");
      label("VIDEO CASSETTE RECORDER  RV-S7", 0.32, 0.885, 20);
    });
  }

  /** デッキ全体の座標での、カセットの位置 (0 = 口から出ている、1 = 収まった) */
  private carry(k: number): THREE.Vector3 {
    // はじめの 6 割で奥へ引き込み、残りで下りる
    const e = (t: number) => t * t * (3 - 2 * t);
    const slide = e(Math.min(1, k / 0.62)), drop = e(Math.max(0, (k - 0.66) / 0.34));
    return new THREE.Vector3(SLOT.x, SLOT.y + (SEAT.y - SLOT.y) * drop, OUT_Z + (SEAT.z - OUT_Z) * slide);
  }

  /** 口に差し込む直前と、差し込んだところ (部屋の座標) */
  mouth(before: boolean): THREE.Vector3 {
    const p = this.carry(0);
    if (before) p.add(new THREE.Vector3(0, 0.12, 1.1));
    return this.group.localToWorld(p);
  }

  update(dt: number): void {
    const s = this.state;
    const ease = (tau: number) => 1 - Math.exp(-dt / tau);
    for (const k of this.keys) {
      k.press += (k.want - k.press) * ease(0.025);
      k.mesh.position.z = k.z - 0.035 * k.press;
    }
    // 開くときはゆっくり、閉まるときは重みで速く。上の棚に当たらない角度で止める
    this.lift += ((this.opened ? 1 : 0) - this.lift) * ease(this.opened ? 0.16 : 0.09);
    this.lid.rotation.x = -this.lift * LID;
    if (!s) return;
    this.carriage += (s.carriage - this.carriage) * ease(0.03);
    this.threadShown += (s.thread - this.threadShown) * ease(0.03);
    if (Math.abs(s.thread - this.threadShown) < 0.002) this.threadShown = s.thread;
    this.inside.intensity += ((s.power ? 2.6 * this.lift : 0) - this.inside.intensity) * ease(0.12);
    this.lamps.power.emissiveIntensity = s.power ? 0 : 1.1;
    this.lamps.play.emissiveIntensity = s.mode === "play" || s.mode === "thread" ? 1.6 : 0;
    this.lamps.pause.emissiveIntensity = s.mode === "still" ? 1.6 : 0;

    const loaded = this.holding;
    let push = 0;
    if (loaded) {
      const c = this.cassette;
      c.group.position.copy(this.carry(this.carriage));
      c.group.rotation.set(0, 0, 0);
      c.wind(s.wound, s.seconds);
      c.open(Math.min(1, Math.max(0, (this.carriage - 0.7) / 0.3)));
      push = Math.min(1, Math.max(0, (c.group.position.z + TAPE.d / 2 - (D / 2 - 0.3)) / 0.3));
    }
    this.door.rotation.x += (push * 1.42 - this.door.rotation.x) * ease(0.04);

    // 通常再生のテープは毎秒 33.35 mm (1 単位 = 100 mm)。早い動きは、止まって見えない速さに抑える
    const speed = s.speed * 0.3335 * dt * (s.ep ? 1 / 3 : 1);
    if (loaded) this.cassette.turn(speed);
    const turning = s.drum ? Math.min(1, 1) : 0;
    this.drumSpeed += (turning - this.drumSpeed) * ease(0.35);
    this.mechanism.spin(this.drumSpeed * 0.83, Math.min(0.02, Math.max(-0.02, s.thread >= 1 ? speed : 0)));
    this.mechanism.thread(this.threadShown, loaded && this.carriage > 0.97);
    this.drawVfd(s);
  }

  private drumSpeed = 0;

  private drawVfd(s: DeckState): void {
    const now = new Date();
    const blink = now.getMilliseconds() < 500;
    const bars = this.levels.map((l) => Math.round(Math.min(1, Math.max(0, 1 + Math.log10(Math.max(l, 1e-4)) / 1.9)) * 14));
    const at = Math.floor(performance.now() / 110) % 4;
    const moving = ["ff", "rew", "cue", "review", "thread", "unthread", "insert", "eject", "loading"].includes(s.mode);
    const time = `${now.getHours()}:${String(now.getMinutes()).padStart(2, "0")}`;
    const key = [s.power, s.mode, s.counter, s.remain, s.display, s.tape, s.ep, s.hifi, s.searching, bars, moving && at, time, blink].join();
    if (key === this.vfdKey) return;
    this.vfdKey = key;

    const c = this.vfd.image as HTMLCanvasElement;
    const g = c.getContext("2d")!;
    g.fillStyle = "#020504";
    g.fillRect(0, 0, VFD.w, VFD.h);
    const lit = (on: boolean) => {
      g.fillStyle = GLOW;
      g.globalAlpha = on ? 1 : 0.035;
      g.shadowColor = GLOW;
      g.shadowBlur = on ? 10 : 0;
    };
    const text = (t: string, x: number, y: number, size: number, on: boolean, font = PRINT) => {
      lit(on);
      g.font = `600 ${size}px ${font}`;
      g.textBaseline = "alphabetic";
      g.fillText(t, x, y);
    };
    // 7 セグメントの数字。消えている棒もうっすら見える
    const seg = '"DSEG7 Classic", monospace';
    const digits = (t: string, ghost: string, size: number) => {
      g.textAlign = "right";
      text(ghost, 812, 148, size, false, seg);
      text(t, 812, 148, size, true, seg);
      g.textAlign = "left";
    };
    const two = (n: number) => String(n).padStart(2, "0");
    if (!s.power) {
      // 待機中は時計だけ
      g.save();
      digits(`${now.getHours()}${blink ? ":" : " "}${two(now.getMinutes())}`, "88:88", 104);
      g.restore();
      g.globalAlpha = 0.45;
      g.fillStyle = "#020504";
      g.shadowBlur = 0;
      g.fillRect(0, 0, VFD.w, VFD.h);
      g.globalAlpha = 1;
      this.vfd.needsUpdate = true;
      return;
    }
    if (s.display === 2) digits(`${now.getHours()}${blink ? ":" : " "}${two(now.getMinutes())}`, "88:88", 104);
    else {
      const v = s.display === 1 ? s.remain : s.counter;
      const a = Math.abs(v);
      digits(`${v < 0 ? "-" : ""}${Math.floor(a / 3600)}:${two(Math.floor(a / 60) % 60)}:${two(a % 60)}`, "-8:88:88", 104);
    }
    text("REMAIN", 330, 30, 24, s.display === 1);
    text("COUNTER", 460, 30, 24, s.display === 0);
    text("CLOCK", 610, 30, 24, s.display === 2);

    // 動作の印
    const tri = (x: number, dir: number, on: boolean) => {
      lit(on);
      g.beginPath();
      g.moveTo(x - 20 * dir, 66);
      g.lineTo(x + 24 * dir, 96);
      g.lineTo(x - 20 * dir, 126);
      g.fill();
    };
    const m = s.mode;
    const fwd = m === "play" || m === "cue" || m === "ff", back = m === "rew" || m === "review";
    tri(62, -1, back && (at + 1) % 4 < 3);
    tri(108, -1, back && (at + 3) % 4 < 3);
    tri(172, 1, fwd && (m === "play" || at % 4 < 3));
    tri(218, 1, (m === "cue" || m === "ff") && (at + 2) % 4 < 3);
    lit(m === "still");
    g.fillRect(262, 68, 13, 56);
    g.fillRect(284, 68, 13, 56);

    // カセットの印
    const box = !!s.tape && (!(m === "insert" || m === "eject" || m === "loading" || m === "out") || blink);
    lit(box);
    g.lineWidth = 5;
    g.strokeStyle = GLOW;
    g.strokeRect(858, 70, 118, 62);
    for (const [i, x] of [890, 944].entries()) {
      g.beginPath();
      g.arc(x, 101, 15, 0, 7);
      g.stroke();
      if (box) for (let k = 0; k < 3; k++) {
        const spin = moving || m === "play" ? at * 0.55 * (back ? -1 : 1) : 0;
        const a = (k * Math.PI * 2) / 3 + spin + i;
        g.beginPath();
        g.moveTo(x, 101);
        g.lineTo(x + 13 * Math.cos(a), 101 - 13 * Math.sin(a));
        g.stroke();
      }
    }
    text("SP", 858, 40, 28, !!s.tape && !s.ep);
    text("EP", 926, 40, 28, !!s.tape && s.ep);
    text("Hi-Fi", 40, 40, 30, s.hifi);
    text("AUTO TRACKING", 130, 32, 20, s.searching && blink);

    // 音量計
    for (const [row, n] of bars.entries()) {
      text(row ? "R" : "L", 40, 190 + row * 32, 22, true);
      for (let i = 0; i < 14; i++) {
        lit(i < n);
        if (i >= 11 && i < n) g.fillStyle = "#ff8a5a";
        g.fillRect(74 + i * 54, 174 + row * 32, 46, 16);
      }
    }
    text("dB", 850, 206, 22, true);
    g.globalAlpha = 1;
    g.shadowBlur = 0;
    this.vfd.needsUpdate = true;
  }
}
