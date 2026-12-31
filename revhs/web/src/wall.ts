// 壁の箱。カメラやほかのアプリの映像を液晶とボタンで選び、箱から出ている線でデッキの裏の入力へ送る。
// 選べるものの一覧と選んだものは `revhs/host` が持ち、ここでは液晶に書いて、押したボタンを伝える。
import * as THREE from "three";
import { type Jack, MOVE, SETTLE, jack, part, plug, rubber } from "./cable.ts";
import { stamp, typeset, width } from "./jis.ts";
import type { Link, SourceKind, WallButton, WallState } from "./link.ts";
import { models } from "./model.ts";
import { canvas, type Grain } from "./textures.ts";
import { type Touch, touchable } from "./touch.ts";
import { say } from "./words.ts";

const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);

/** 液晶の点の数 */
const LCD = { cols: 186, rows: 63 };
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
  return { title, right: `${s.index}/${s.count}`, name: s.name ?? "", foot: say("▲▼選ぶ ENTER決める", "▲▼ select  ENTER set") };
}

interface Tail {
  plug: THREE.Object3D;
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
  part: THREE.Object3D;
  z: number;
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
  /** 伝えた状態が返ってくるのを待つ、残りの時間 */
  private unsure = 0;
  private moving = false;
  /** もう近づいている */
  close = false;

  /** デッキを部屋に置いてから作る */
  constructor(
    private link: Link,
    at: THREE.Vector3,
    /** 台の上面の高さ */
    board: number,
    grain: Grain,
    private sfx: { key(at: THREE.Vector3, down: boolean): void; plug(at: THREE.Vector3, into: boolean): void },
    onBox: () => void,
    onWire: () => void,
  ) {
    const model = models.wallbox;
    model.grain("shell", grain, 1.2);
    const box = model.group;
    box.position.copy(at);
    this.group.add(box);

    // 液晶: 窓の奥に、裏から照らした板
    this.ink.canvas.width = LCD.cols;
    this.ink.canvas.height = LCD.rows;
    this.lcd = canvas(LCD.cols * DOT, LCD.rows * DOT, () => {});
    const glass = new THREE.MeshStandardMaterial({ color: "#000", emissive: "#fff", emissiveMap: this.lcd, emissiveIntensity: 0.62, roughness: 0.25 });
    model.dress("lcd", glass);

    // ボタン。種類のボタンの上には、映しているものを示すランプ
    const button = (id: WallButton, name: string) => {
      const b = model.part(`button_${id}`);
      const k: Key = { part: b, z: b.position.z, press: 0, want: 0 };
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
    };
    const kind = (id: SourceKind, name: string) => {
      button(id, name);
      const m = new THREE.MeshStandardMaterial({ color: "#1c0f0c", emissive: "#ff3a18", emissiveIntensity: 0 });
      this.leds.set(id, m);
      model.dress(`lamp_${id}`, m);
    };
    kind("camera", say("カメラを探す", "Find cameras"));
    kind("window", say("ほかのアプリのウィンドウを探す", "Find app windows"));
    kind("ndi", say("NDI を探す", "Find NDI sources"));
    kind("spout", say("Spout2 を探す", "Find Spout2 senders"));
    button("up", say("前へ", "Previous"));
    button("down", say("次へ", "Next"));
    button("enter", say("これを映す", "Use this source"));
    button("sound", say("音声を入 / 切", "Audio on / off"));
    button("off", say("入力を切る", "Turn the source off"));
    touchable(box, { hint: () => (this.close ? "" : say("壁の箱に近づく", "Move closer to the wall box")), click: onBox });

    // 線: 箱の下から出て壁と台を伝い、デッキの裏で 3 本に分かれる
    const wire = new THREE.Group();
    this.group.add(wire);
    // 端子はデッキの裏にあるので、+Z を外向き (部屋の -Z) にした座標で組む
    const side = new THREE.Group();
    const input = models.deck.part("input");
    input.getWorldPosition(side.position);
    input.getWorldQuaternion(side.quaternion);
    side.updateMatrixWorld();
    wire.add(side);
    this.side = side;
    const row: Jack[] = ["composite", "left", "right"];
    const jacks = row.map((k) => side.worldToLocal(jack(models.deck, "input", k)));
    const r = 0.042;
    const floor = board - side.position.y;
    this.low = floor + 0.024;
    const split = V(side.position.x - 1.15, board + r, side.position.z - 0.6);
    this.fork = side.worldToLocal(split.clone());
    // 線の出口
    const bushing = model.part("bushing");
    const exit = bushing.getWorldPosition(V(0, 0, 0));
    const path = [
      V(exit.x, exit.y + 0.05, exit.z),
      V(exit.x, exit.y - 0.17, exit.z + 0.01),
      V(exit.x - 0.02, board + 0.3, 0.16),
      V(exit.x + 0.08, board + r, 0.34),
      V(split.x - 0.35, board + r, split.z),
      split,
    ];
    const lay = (points: THREE.Vector3[], n: number, radius: number) => new THREE.TubeGeometry(new THREE.CatmullRomCurve3(points, false, "centripetal"), n, radius, 10);
    const tube = (g: THREE.BufferGeometry, to: THREE.Object3D) => {
      const o = new THREE.Mesh(g, rubber);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };
    tube(lay(path, 100, r), wire);
    const splitter = models.plugs.part("splitter");
    splitter.position.set(split.x, board + 0.058, split.z);
    splitter.rotation.y = Math.PI / 2;
    wire.add(splitter);
    this.tails = row.map((k, i) => {
      const p = plug(k);
      side.add(p);
      return { plug: p, tube: tube(new THREE.BufferGeometry(), side), jack: jacks[i].clone().add(V(0, 0, 0.03)), rest: V(-0.32 + i * 0.27, floor + 0.078, 0.2), yaw: 0.35, lane: i * 0.06, out: 1, wait: 0 };
    });
    // 細い線は狙いにくいので、端子のまわりと、台に置いたプラグのまわりごと触れるようにする
    const reach = (w: number, h: number, d: number, x: number, y: number, z: number) => {
      const o = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), new THREE.MeshBasicMaterial({ visible: false }));
      o.position.set(x, y, z);
      side.add(o);
    };
    reach(Math.abs(jacks[0].x - jacks[2].x) + 0.4, 0.5, 0.55, 0, 0, 0.28);
    reach(1.7, 0.4, 0.95, 0.4, floor + 0.2, 0.5);
    const touch: Touch = {
      hint: () => (this.want ? say("壁の箱の線を抜く", "Unplug the wall box") : say("壁の箱の線をデッキにさす", "Plug the wall box into the deck")),
      mark: () => [wire],
      off: () => this.moving,
      click: onWire,
    };
    for (const o of [wire, input, bushing]) touchable(o, touch);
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
  set(s: WallState): void {
    const wired = s.wire;
    const before = this.state;
    this.state = s;
    if (before?.name !== s.name || before.choosing !== s.choosing) this.scroll = 0;
    for (const [k, m] of this.leds) m.emissiveIntensity = s.source !== k ? 0 : s.live === "on" ? 1.6 : 0.5;
    if (wired === this.told) {
      this.unsure = 0;
      return;
    }
    if (this.unsure > 0) return;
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
    this.unsure = SETTLE;
    this.link.wire(on);
  }

  update(dt: number): void {
    for (const k of this.keys) {
      k.press += (k.want - k.press) * (1 - Math.exp(-dt / 0.03));
      k.part.position.z = k.z - 0.022 * k.press;
    }
    this.unsure -= dt;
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
    // 字は 1 ドットが液晶の 1 点
    const put = (line: ReturnType<typeof typeset>, x: number, y: number) => {
      for (const glyph of line) {
        stamp(g, glyph, x, y);
        x += glyph.w;
      }
    };
    const right = typeset(text.right), name = typeset(text.name);
    put(typeset(text.title), 5, 3);
    put(right, cols - 5 - width(right), 3);
    put(typeset(text.foot), 5, 45);
    g.fillRect(4, 21, cols - 8, 1);
    this.over = Math.max(0, width(name) - (cols - 10));
    g.save();
    g.beginPath();
    g.rect(5, 23, cols - 10, 20);
    g.clip();
    put(name, 5 - shift, 25);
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
