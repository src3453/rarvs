// 壁の箱。カメラやほかのアプリの映像を液晶とボタンで選び、箱から出ている線でテレビのビデオ 2 へ送る。
// 選べるものの一覧と選んだものは `revhs/host` が持ち、ここでは液晶に書いて、押したボタンを伝える。
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import { type Jack, MOVE, type Panel, fittings, part } from "./cable.ts";
import type { Link, SourceKind, WallButton, WallState } from "./link.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);

const BODY = { w: 1.56, h: 1.16, d: 0.24 };
/** 液晶の大きさと、その点の数 */
const LCD = { w: 1.3, h: 0.44, cols: 186, rows: 63 };
/** 1 点を描く画素の数 */
const DOT = 6;
/** 長い名前を送る速さ [点/秒] と、送り始めるまで [秒] */
const SCROLL = 30;
const SCROLL_AFTER = 1.5;

const KINDS: Record<SourceKind, string> = { camera: "CAMERA", window: "WINDOW", ndi: "NDI", spout: "SPOUT2" };

const TROUBLE: Record<NonNullable<WallState["trouble"]>, string> = {
  unsupported: say("この環境では使えません", "Not available on this OS"),
  runtime: say("NDI ランタイムがありません", "NDI runtime not found"),
  ffmpeg: say("ffmpeg が見つかりません", "ffmpeg not found"),
  failed: say("一覧を読めません", "Cannot list sources"),
};

const LIVE: Record<NonNullable<WallState["live"]>, string> = {
  waiting: say("映像を待っています", "Waiting for video"),
  on: say("出力中", "On air"),
  lost: say("入力が終わりました", "Source has ended"),
  failed: say("つなげませんでした", "Cannot connect"),
};

/** 液晶の 3 行と、1 行目の右端 */
function lines(s: WallState): { title: string; right: string; name: string; foot: string } {
  if (!s.kind) return { title: say("入力なし", "NO INPUT"), right: "", name: say("下のボタンで種類を選ぶ", "Choose a source type"), foot: "" };
  const title = KINDS[s.kind];
  if (!s.choosing) {
    const silent = s.kind === "camera" || s.kind === "spout";
    const right = silent ? say("音声なし", "NO AUDIO") : s.sound ? say("音声 入", "AUDIO ON") : say("音声 切", "AUDIO OFF");
    return { title, right, name: s.name ?? "", foot: s.live ? LIVE[s.live] : "" };
  }
  if (s.scanning) return { title, right: "", name: say("探しています…", "Searching…"), foot: "" };
  if (s.trouble) return { title, right: "", name: TROUBLE[s.trouble], foot: "" };
  if (!s.count) return { title, right: "0/0", name: say("見つかりません", "Nothing found"), foot: "" };
  return { title, right: `${s.index}/${s.count}`, name: s.name ?? "", foot: say("▲▼ 選ぶ   ENTER 決める", "▲▼ select  ENTER set") };
}

interface Tail {
  plug: THREE.Group;
  tube: THREE.Mesh;
  jack: THREE.Vector3;
  rest: THREE.Vector3;
  yaw: number;
  /** ほかの線と重ならないようにずらす幅 */
  lane: number;
  /** 0 = ささっている、1 = 台の上 */
  out: number;
  wait: number;
}

interface Key {
  mesh: THREE.Mesh;
  press: number;
  want: number;
}

export class WallBox {
  readonly group = new THREE.Group();
  private state: WallState | null = null;
  private drawn = "";
  private scroll = 0;
  /** 名前が液晶からはみ出す長さ [点] */
  private over = 0;
  /** 字を書いて、点に直す前の小さな画像 */
  private ink = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
  private lcd: THREE.CanvasTexture;
  private leds = new Map<SourceKind, THREE.MeshStandardMaterial>();
  private keys: Key[] = [];
  private side: THREE.Group;
  private tails: Tail[];
  /** 線が分かれるところ (ここから下は `side` の座標) */
  private fork: THREE.Vector3;
  private low: number;
  /** 線を、さしておきたいか */
  private want = false;
  /** 本体に最後に伝えた・聞いた状態 */
  private told: boolean | null = null;
  private moving = false;

  constructor(
    private link: Link,
    at: THREE.Vector3,
    tv: Panel,
    /** 台の上面の高さ */
    board: number,
    grain: THREE.Texture,
    private sfx: { key(at: THREE.Vector3, down: boolean): void; plug(at: THREE.Vector3, into: boolean): void },
    onBox: () => void,
    onWire: () => void,
  ) {
    const box = new THREE.Group();
    box.position.copy(at);
    this.group.add(box);
    const add = (g: THREE.BufferGeometry, m: THREE.Material, x: number, y: number, z: number, to: THREE.Object3D = box) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };
    const shell = new THREE.MeshStandardMaterial({ color: "#b9b3a2", roughness: 0.6, bumpMap: grain, bumpScale: 0.4 });
    const dark = new THREE.MeshStandardMaterial({ color: "#1a1b1c", roughness: 0.45 });
    const cap = new THREE.MeshStandardMaterial({ color: "#4b4a46", roughness: 0.55 });
    const steel = new THREE.MeshStandardMaterial({ color: "#a9abad", roughness: 0.35, metalness: 0.9 });
    add(new RoundedBoxGeometry(BODY.w, BODY.h, BODY.d, 4, 0.035), shell, 0, 0, BODY.d / 2);
    for (const x of [-1, 1]) for (const y of [-1, 1]) add(new THREE.CylinderGeometry(0.022, 0.022, 0.012, 16).rotateX(Math.PI / 2), steel, x * (BODY.w / 2 - 0.06), y * (BODY.h / 2 - 0.06), BODY.d);

    // 液晶: 窓の奥に、裏から照らした板
    add(new RoundedBoxGeometry(LCD.w + 0.08, LCD.h + 0.08, 0.03, 3, 0.012), dark, 0, 0.27, BODY.d);
    this.ink.canvas.width = LCD.cols;
    this.ink.canvas.height = LCD.rows;
    this.lcd = canvas(LCD.cols * DOT, LCD.rows * DOT, () => {});
    const glass = new THREE.MeshStandardMaterial({ color: "#000", emissive: "#fff", emissiveMap: this.lcd, emissiveIntensity: 0.62, roughness: 0.25 });
    add(new THREE.PlaneGeometry(LCD.w, LCD.h), glass, 0, 0.27, BODY.d + 0.017).castShadow = false;

    // ボタン。種類のボタンの上には、映しているものを示すランプ
    const face = BODY.d + 0.01;
    const printed: [string, number, number][] = [];
    const button = (id: WallButton, x: number, y: number, w: number, label: string, name: string) => {
      const b = add(new RoundedBoxGeometry(w, 0.085, 0.07, 3, 0.018), cap, x, y, face);
      const k: Key = { mesh: b, press: 0, want: 0 };
      this.keys.push(k);
      const move = (down: boolean) => {
        k.want = down ? 1 : 0;
        this.sfx.key(b.getWorldPosition(V(0, 0, 0)), down);
      };
      touchable(b, {
        hint: () => name,
        press: () => move(true),
        release: () => {
          move(false);
          link.wall(id);
        },
      });
      printed.push([label, x, y - 0.085]);
    };
    const kind = (id: SourceKind, x: number, name: string) => {
      button(id, x, -0.16, 0.26, KINDS[id], name);
      const m = new THREE.MeshStandardMaterial({ color: "#1c0f0c", emissive: "#ff3a18", emissiveIntensity: 0 });
      this.leds.set(id, m);
      add(new THREE.CircleGeometry(0.014, 16), m, x, -0.085, BODY.d + 0.002).castShadow = false;
    };
    kind("camera", -0.51, say("カメラを探す", "Find cameras"));
    kind("window", -0.17, say("ほかのアプリのウィンドウを探す", "Find app windows"));
    kind("ndi", 0.17, say("NDI を探す", "Find NDI sources"));
    kind("spout", 0.51, say("Spout2 を探す", "Find Spout2 senders"));
    button("up", -0.58, -0.4, 0.16, "▲", say("前へ", "Previous"));
    button("down", -0.36, -0.4, 0.16, "▼", say("次へ", "Next"));
    button("enter", -0.08, -0.4, 0.26, "ENTER", say("これを映す", "Use this source"));
    button("sound", 0.27, -0.4, 0.2, "AUDIO", say("音声を入 / 切", "Audio on / off"));
    button("off", 0.56, -0.4, 0.2, "OFF", say("入力を切る", "Turn the source off"));
    const print = canvas(1560, 1160, (g, w, h) => {
      g.clearRect(0, 0, w, h);
      g.fillStyle = "#2b2a27";
      g.textAlign = "center";
      g.textBaseline = "middle";
      g.font = `600 42px ${PRINT}`;
      for (const [t, x, y] of printed) g.fillText(t, (x / BODY.w + 0.5) * w, (0.5 - y / BODY.h) * h);
    });
    const sheet = add(new THREE.PlaneGeometry(BODY.w, BODY.h), new THREE.MeshStandardMaterial({ map: print, transparent: true, roughness: 0.7 }), 0, 0, BODY.d + 0.0015);
    sheet.castShadow = false;
    touchable(box, { hint: () => say("壁の箱に近づく", "Move closer to the wall box"), click: onBox });

    // 線: 箱の下から出て壁と台を伝い、テレビの横で 3 本に分かれる
    const wire = new THREE.Group();
    this.group.add(wire);
    // 端子はテレビの右の側面にあるので、+Z を外向き (部屋の +X) にした座標で組む
    const side = new THREE.Group();
    side.position.copy(tv.at);
    side.rotation.y = Math.PI / 2;
    side.updateMatrixWorld();
    wire.add(side);
    this.side = side;
    const { panel, plug, rubber } = fittings(side, grain);
    const row: Jack[] = ["composite", "left", "right"];
    const jack = panel({ ...tv, at: V(0, 0, 0) }, "INPUT 2", row);
    const r = 0.042;
    const floor = board - tv.at.y;
    this.low = floor + 0.024;
    const split = V(tv.at.x + 0.8, board + r, tv.at.z - 1.6);
    this.fork = side.worldToLocal(split.clone());
    const bottom = at.y - BODY.h / 2;
    const path = [
      V(at.x, bottom + 0.02, BODY.d / 2),
      V(at.x, bottom - 0.2, BODY.d / 2 + 0.01),
      V(at.x - 0.02, board + 0.3, 0.22),
      V(at.x + 0.04, board + r, 0.75),
      V(at.x + 0.2, board + r, 1.7),
      V(split.x + 0.02, board + r, split.z - 0.35),
      split,
    ];
    const lay = (points: THREE.Vector3[], n: number, radius: number) => new THREE.TubeGeometry(new THREE.CatmullRomCurve3(points, false, "centripetal"), n, radius, 10);
    add(lay(path, 100, r), rubber, 0, 0, 0, wire);
    add(new THREE.CylinderGeometry(0.06, 0.07, 0.1, 20), dark, at.x, bottom - 0.03, BODY.d / 2, wire);
    add(new THREE.CylinderGeometry(0.058, 0.058, 0.2, 20).rotateX(Math.PI / 2), dark, split.x, board + 0.058, split.z, wire);
    this.tails = row.map((k, i) => {
      const tube = add(new THREE.BufferGeometry(), rubber, 0, 0, 0, side);
      return { plug: plug(k), tube, jack: jack(k).add(V(0, 0, 0.03)), rest: V(0.22 + i * 0.22, floor + 0.078, 0.2), yaw: 0.35, lane: i * 0.06, out: 1, wait: 0 };
    });
    // 細い線は狙いにくいので、端子のまわりと、台に置いたプラグのまわりごと触れるようにする
    const reach = (w: number, h: number, d: number, x: number, y: number, z: number) => {
      const o = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), new THREE.MeshBasicMaterial({ visible: false }));
      o.position.set(x, y, z);
      side.add(o);
    };
    reach(0.42, tv.pitch * 3 + 0.2, 0.55, 0, 0, 0.28);
    reach(1.5, 0.4, 0.95, 0.85, floor + 0.2, 0.5);
    touchable(wire, {
      hint: () => (this.want ? say("壁の箱の線を抜く", "Unplug the wall box") : say("壁の箱の線をテレビにさす", "Plug the wall box into the TV")),
      off: () => this.moving,
      click: onWire,
    });
    for (const t of this.tails) this.lay(t);
  }

  /** 線をさす・抜く */
  change(): void {
    if (this.moving || this.told === null) return;
    this.start(!this.want);
  }

  private start(on: boolean): void {
    this.want = on;
    this.moving = true;
    this.tails.forEach((t, i) => (t.wait = i * 0.22));
  }

  /** デッキ本体の状態に合わせる */
  set(s: WallState, wired: boolean): void {
    const before = this.state;
    this.state = s;
    if (before?.name !== s.name || before.choosing !== s.choosing) this.scroll = 0;
    for (const [k, m] of this.leds) m.emissiveIntensity = s.source !== k ? 0 : s.live === "on" ? 1.6 : 0.5;
    if (wired === this.told) return;
    const first = this.told === null;
    this.told = wired;
    // 自分で動かしている途中なら、手の動きのほうが先に進んでいる
    if (this.moving || wired === this.want) return;
    if (!first) return this.start(wired);
    this.want = wired;
    for (const t of this.tails) {
      t.out = wired ? 0 : 1;
      this.lay(t);
    }
  }

  private tell(on: boolean): void {
    if (this.told === on) return;
    this.told = on;
    this.link.wire(on);
  }

  update(dt: number): void {
    for (const k of this.keys) {
      k.press += (k.want - k.press) * (1 - Math.exp(-dt / 0.03));
      k.mesh.position.z = BODY.d + 0.01 - 0.022 * k.press;
    }
    this.scroll += dt;
    this.draw();
    if (!this.moving) return;
    const goal = this.want ? 0 : 1;
    for (const t of this.tails) {
      if (t.out === goal) continue;
      if (t.wait > 0) {
        t.wait -= dt;
        continue;
      }
      if (t.out === 0) {
        this.sfx.plug(this.side.localToWorld(t.jack.clone()), false);
        // 映像の線が抜けた時点で、信号は切れる
        this.tell(false);
      }
      t.out = THREE.MathUtils.clamp(t.out + (goal ? dt : -dt) / MOVE, 0, 1);
      if (t.out === 0) this.sfx.plug(this.side.localToWorld(t.jack.clone()), true);
      this.lay(t);
    }
    if (this.tails.some((t) => t.out !== goal)) return;
    this.moving = false;
    this.tell(this.want);
  }

  /** プラグの位置から、分かれた先の線の形を作り直す */
  private lay(t: Tail): void {
    // まっすぐ引き抜いてから、弧を描いて台に置く
    const pull = part(t.out, 0, 0.4), drop = part(t.out, 0.35, 1);
    const p = t.jack.clone();
    p.z += 0.3 * pull;
    p.lerp(t.rest, drop);
    p.y += 0.16 * Math.sin(Math.PI * drop);
    t.plug.position.copy(p);
    t.plug.rotation.set(0.25 * Math.sin(Math.PI * drop), t.yaw * drop, 0);
    const back = V(0, 0, 1).applyEuler(t.plug.rotation);
    const end = p.clone().addScaledVector(back, 0.36);
    const near = end.clone().addScaledVector(back, 0.13);
    near.y = Math.max(this.low, near.y - 0.03);
    const land = V(near.x + 0.12 + t.lane, this.low, near.z + 0.08 + t.lane);
    const turn = V((near.x + this.fork.x) / 2 + 0.12, this.low, (near.z + this.fork.z) / 2 + 0.12);
    const points = [end, near, near.clone().lerp(land, 0.55), land, turn, this.fork.clone().add(V(-0.16, 0, 0.02)), this.fork];
    for (const q of points) q.y = Math.max(this.low, q.y);
    t.tube.geometry.dispose();
    t.tube.geometry = new THREE.TubeGeometry(new THREE.CatmullRomCurve3(points, false, "centripetal"), 48, 0.022, 8);
  }

  /** 液晶を書き直す。小さく書いた字を、点が並んだ絵に直す */
  private draw(): void {
    if (!this.state) return;
    const text = lines(this.state);
    const g = this.ink;
    const { cols, rows } = LCD;
    // はみ出す名前は、少し待ってから左へ送り、終わりまで見せたら戻る
    const run = this.over > 0 ? Math.max(0, this.scroll - SCROLL_AFTER) * SCROLL : 0;
    if (run > this.over + SCROLL * SCROLL_AFTER) this.scroll = 0;
    const shift = Math.round(Math.min(run, this.over));
    const key = JSON.stringify([text, shift]);
    if (key === this.drawn) return;
    this.drawn = key;
    g.fillStyle = "#fff";
    g.fillRect(0, 0, cols, rows);
    g.fillStyle = "#000";
    g.textBaseline = "middle";
    const font = (size: number) => (g.font = `${size}px "MS Gothic", "Osaka-Mono", "Noto Sans Mono CJK JP", monospace`);
    font(14);
    g.fillText(text.title, 5, 12);
    g.textAlign = "right";
    g.fillText(text.right, cols - 5, 12);
    g.textAlign = "left";
    g.fillText(text.foot, 5, 53);
    g.fillRect(4, 21, cols - 8, 1);
    font(16);
    this.over = Math.max(0, Math.ceil(g.measureText(text.name).width) - (cols - 10));
    g.save();
    g.beginPath();
    g.rect(5, 23, cols - 10, 20);
    g.clip();
    g.fillText(text.name, 5 - shift, 34);
    g.restore();
    const bits = g.getImageData(0, 0, cols, rows).data;
    const c = this.lcd.image as HTMLCanvasElement;
    const out = c.getContext("2d")!;
    out.fillStyle = "#93b23c";
    out.fillRect(0, 0, c.width, c.height);
    // 消えている点も、うっすら見える
    for (const [on, color] of [[false, "#8aa838"], [true, "#0c1406"]] as const) {
      out.fillStyle = color;
      for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) if (bits[(y * cols + x) * 4] < 175 === on) out.fillRect(x * DOT, y * DOT, on ? DOT : DOT - 1, on ? DOT : DOT - 1);
    }
    this.lcd.needsUpdate = true;
  }
}
