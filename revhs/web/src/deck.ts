// ビデオデッキ。蓋を開けると、テープがドラムに巻かれていくところが見える。
import * as THREE from "three";
import { Cassette, TAPE } from "./cassette.ts";
import type { DeckButton, DeckState, Link } from "./link.ts";
import { Mechanism } from "./mechanism.ts";
import { models } from "./model.ts";
import { PRINT, canvas, type Grain } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

/** 箱の前の端。ここから下の寸法は `assets/models/deck.glb` の形に合わせてある */
const FRONT = 1.7;
/** カセットの口の中心 */
const SLOT = { x: -0.85, y: 0.71 };
/** 収まったときの中心と、口から出ているときの奥行き */
const SEAT = { y: 0.34, z: 0.7 };
const OUT_Z = 1.76;
/** 蓋の開く角度 */
const LID = 0.97;

const GLOW = "#7dffe0";
const VFD = { w: 1024, h: 232 };

export class VideoDeck {
  readonly group: THREE.Group;
  readonly cassette = new Cassette();
  readonly mechanism = new Mechanism();
  readonly lid: THREE.Object3D;
  /** 蓋を開けてあるか。普段は閉じている */
  opened = false;
  private lift = 0;
  state: DeckState | null = null;
  levels: [number, number] = [0, 0];
  private vfd: THREE.CanvasTexture;
  private vfdKey = "";
  private door: THREE.Object3D;
  private inside: THREE.PointLight;
  private keys: { part: THREE.Object3D; z: number; press: number; want: number }[] = [];
  /** ビデオスイッチの横の、選んでいる映像を示すランプ */
  private chosen: Record<DeckState["source"], THREE.MeshStandardMaterial>;
  private lamps: Record<string, THREE.MeshStandardMaterial> = {};
  private carriage = 0;
  private threadShown = 0;
  /** カセットを棚や手元から受け取って、デッキの中で動かしている */
  holding = false;

  constructor(link: Link, sfx: (kind: "key" | "relay", at: THREE.Vector3, down: boolean) => void, grain: Grain) {
    const model = models.deck;
    this.group = model.group;
    model.grain("shell", grain, 1.2);
    // 天板。奥の辺を軸に開く
    this.lid = model.part("lid");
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
    // 表示の言語で変わるので、ここで描く
    model.dress("caution", new THREE.MeshStandardMaterial({ map: caution, roughness: 0.8 }));

    // 口のふた。カセットに押されて内側へ跳ね上がる
    this.door = model.part("door");

    // 蛍光表示管
    this.vfd = canvas(VFD.w, VFD.h, (g, w, h) => {
      g.fillStyle = "#020504";
      g.fillRect(0, 0, w, h);
    });
    const tube = new THREE.MeshBasicMaterial({ map: this.vfd, toneMapped: false });
    tube.color.setScalar(1.1);
    model.dress("vfd", tube);
    const pane = new THREE.MeshPhysicalMaterial({ color: "#000", roughness: 0.06, transparent: true, opacity: 0.12, blending: THREE.AdditiveBlending, depthWrite: false });
    model.dress("vfd_glass", pane);

    // ボタン
    const button = (id: DeckButton, name: string, lamp?: string) => {
      const b = model.part(`button_${id}`);
      const e = { part: b, z: b.position.z, press: 0, want: 0 };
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
        model.dress(`lamp_${id}`, l);
      }
    };
    button("power", say("デッキの電源", "Deck power"), "#ff3018");
    button("eject", say("取り出し", "Eject"));
    button("rew", say("巻き戻し", "Rewind"));
    button("play", say("再生", "Play"), "#40ff70");
    button("ff", say("早送り", "Fast forward"));
    button("stop", say("停止", "Stop"));
    button("pause", say("一時停止", "Pause"), "#ffb020");
    button("rec", say("録画", "Record"), "#ff3018");
    button("track_down", say("トラッキング −", "Tracking −"));
    button("track_up", say("トラッキング +", "Tracking +"));
    button("reset", say("カウンタを 0 に", "Counter reset"));
    button("display", say("表示の切り替え", "Display"));
    button("source", say("ビデオスイッチ (デッキ / ライン入力)", "Video switch (deck / line in)"));
    const lamp = (id: DeckState["source"]) => {
      const m = new THREE.MeshStandardMaterial({ color: "#111", emissive: "#40ff70", emissiveIntensity: 0 });
      model.dress(`lamp_source_${id}`, m);
      return m;
    };
    this.chosen = { deck: lamp("deck"), line: lamp("line") };

    this.mechanism.group.position.set(SLOT.x, SEAT.y, SEAT.z);
    this.group.add(this.mechanism.group);
    // 届く距離を箱の奥行きまでにして、外へ漏らさない
    this.inside = new THREE.PointLight("#ffdcae", 0, 2.5, 1);
    this.inside.position.set(0.28, 1.05, -0.7);
    this.group.add(this.inside);
    this.cassette.group.visible = false;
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
      k.part.position.z = k.z - 0.035 * k.press;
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
    this.lamps.play.emissiveIntensity = s.mode === "play" || (s.mode === "thread" && !s.recording) ? 1.6 : 0;
    this.lamps.pause.emissiveIntensity = s.mode === "still" || s.mode === "rec_pause" ? 1.6 : 0;
    this.lamps.rec.emissiveIntensity = s.recording ? 1.8 : 0;
    for (const id of ["deck", "line"] as const) this.chosen[id].emissiveIntensity = s.power && s.source === id ? 1.6 : 0;

    const loaded = this.holding;
    let push = 0;
    if (loaded) {
      const c = this.cassette;
      c.group.position.copy(this.carry(this.carriage));
      c.group.rotation.set(0, 0, 0);
      c.wind(s.wound, s.seconds);
      c.open(Math.min(1, Math.max(0, (this.carriage - 0.7) / 0.3)));
      push = Math.min(1, Math.max(0, (c.group.position.z + TAPE.d / 2 - (FRONT - 0.3)) / 0.3));
    }
    this.door.rotation.x += (push * 1.42 - this.door.rotation.x) * ease(0.04);

    // 通常再生のテープは毎秒 33.35 mm (1 単位 = 100 mm)。早い動きは、止まって見えない速さに抑える
    const speed = s.speed * 0.3335 * dt * { sp: 1, lp: 1 / 2, ep: 1 / 3 }[s.tape_speed];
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
    const key = [s.power, s.mode, s.counter, s.remain, s.display, s.tape, s.tape_speed, s.tape_format, s.hifi, s.searching, s.recording, bars, moving && at, time, blink].join();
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
    const text = (t: string, x: number, y: number, size: number, on: boolean) => {
      lit(on);
      g.font = `600 ${size}px ${PRINT}`;
      g.textBaseline = "alphabetic";
      g.fillText(t, x, y);
    };
    // 7 セグメントの数字。横に縮めた斜体で、消えている棒もうっすら見える
    const digits = (t: string, ghost: string) => {
      g.save();
      g.translate(826, 148);
      g.scale(0.84, 1);
      g.font = 'italic 700 104px "DSEG7 Classic", monospace';
      g.textAlign = "right";
      g.textBaseline = "alphabetic";
      for (const on of [false, true]) {
        lit(on);
        g.fillText(on ? t : ghost, 0, 0);
      }
      g.restore();
    };
    const two = (n: number) => String(n).padStart(2, "0");
    if (!s.power) {
      // 待機中は時計だけ
      g.save();
      digits(`${now.getHours()}${blink ? ":" : " "}${two(now.getMinutes())}`, "88:88");
      g.restore();
      g.globalAlpha = 0.45;
      g.fillStyle = "#020504";
      g.shadowBlur = 0;
      g.fillRect(0, 0, VFD.w, VFD.h);
      g.globalAlpha = 1;
      this.vfd.needsUpdate = true;
      return;
    }
    if (s.display === 2) digits(`${now.getHours()}${blink ? ":" : " "}${two(now.getMinutes())}`, "88:88");
    else {
      const v = s.display === 1 ? s.remain : s.counter;
      const a = Math.abs(v);
      digits(`${v < 0 ? "-" : ""}${Math.floor(a / 3600)}:${two(Math.floor(a / 60) % 60)}:${two(a % 60)}`, "-8:88:88");
    }
    text("REMAIN", 330, 30, 24, s.display === 1);
    text("COUNTER", 460, 30, 24, s.display === 0);
    text("CLOCK", 610, 30, 24, s.display === 2);
    if (s.recording) {
      lit(true);
      g.fillStyle = g.shadowColor = "#ff5a3c";
      g.font = `600 30px ${PRINT}`;
      g.fillText("REC", 752, 34);
      g.beginPath();
      g.arc(736, 24, 9, 0, 7);
      g.fill();
    } else text("REC", 752, 34, 30, false);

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
    const run = m === "play" || m === "rec";
    const fwd = run || m === "cue" || m === "ff", back = m === "rew" || m === "review";
    tri(62, -1, back && (at + 1) % 4 < 3);
    tri(108, -1, back && (at + 3) % 4 < 3);
    tri(172, 1, fwd && (run || at % 4 < 3));
    tri(218, 1, (m === "cue" || m === "ff") && (at + 2) % 4 < 3);
    lit(m === "still" || m === "rec_pause");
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
        const spin = moving || run ? at * 0.55 * (back ? -1 : 1) : 0;
        const a = (k * Math.PI * 2) / 3 + spin + i;
        g.beginPath();
        g.moveTo(x, 101);
        g.lineTo(x + 13 * Math.cos(a), 101 - 13 * Math.sin(a));
        g.stroke();
      }
    }
    for (const [i, v] of (["sp", "lp", "ep"] as const).entries()) text(v.toUpperCase(), 846 + i * 50, 40, 28, !!s.tape && s.tape_speed === v);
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
    text("S-VHS", 852, 176, 44, !!s.tape && s.tape_format === "svhs");
    text("dB", 850, 218, 22, true);
    g.globalAlpha = 1;
    g.shadowBlur = 0;
    this.vfd.needsUpdate = true;
  }
}
