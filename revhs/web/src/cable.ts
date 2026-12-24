// デッキとテレビをつなぐ線。どちらも前面の下側に端子があり、映像は黄色の端子か S 端子のどちらかにささっている。
// 使っていないほうの線は、台の上に置いてある。
import * as THREE from "three";
import type { Cable, Link } from "./link.ts";
import { type Model, models } from "./model.ts";
import { type Touch, touchable } from "./touch.ts";
import { say } from "./words.ts";
import { type Grain } from "./textures.ts";

const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);
const UP = V(0, 1, 0);
export type Jack = Cable | "left" | "right";
/** 抜く・さすのにかかる時間 [秒] */
export const MOVE = 0.55;
/** 線の状態をデッキ本体に伝えてから、行き違いで届く古い状態を聞き流す時間 [秒] */
export const SETTLE = 2;

interface End {
  plug: THREE.Object3D;
  /** 端子の位置と、台に置いたときの位置・向き */
  jack: THREE.Vector3;
  rest: THREE.Vector3;
  yaw: number;
  /** 0 = ささっている、1 = 台の上 */
  out: number;
  want: number;
  wait: number;
}

interface Lead {
  ends: [End, End];
  tube: THREE.Mesh;
  radius: number;
  /** 台の上を渡るところの奥行き */
  lane: number;
}

export const ease = (t: number) => t * t * (3 - 2 * t);
export const part = (t: number, a: number, b: number) => ease(Math.min(1, Math.max(0, (t - a) / (b - a))));

/** 線の材質 */
export const rubber = new THREE.MeshStandardMaterial({ color: "#1b1c1f", roughness: 0.55 });

/** 端子の差し口の中心 (部屋の座標)。`panel` は、テレビの `input1`・`input2` か、デッキの `output` */
export function jack(model: Model, panel: string, kind: Jack): THREE.Vector3 {
  return model.part(`${panel}_${kind}`).getWorldPosition(new THREE.Vector3());
}

/** プラグ: 原点が根元まで差したときの端子の面、後ろ (+Z) から線が出る */
export function plug(kind: Jack): THREE.Object3D {
  return models.plugs.part(`plug_${kind}`).clone();
}

export class Cables {
  readonly group = new THREE.Group();
  private video: Record<Cable, Lead>;
  /** デッキ本体から最後に聞いた状態 */
  private known: Cable | null | undefined;
  /** 伝えた状態が返ってくるのを待つ、残りの時間 */
  private unsure = 0;
  private swap: { to: Cable; t: number; cut: boolean } | null = null;

  /** テレビとデッキを部屋に置いてから作る */
  constructor(
    private link: Link,
    /** 台の上面の高さ */
    board: number,
    grain: Grain,
    private sfx: (at: THREE.Vector3, into: boolean, metal: boolean) => void,
    onClick: () => void,
  ) {
    models.plugs.grain("shell", grain, 1);
    const jacks = [(k: Jack) => jack(models.tv, "input1", k), (k: Jack) => jack(models.deck, "output", k)];

    const lead = (kind: Jack, radius: number, lane: number, spread = 0): Lead => {
      const ends = jacks.map((j, i): End => {
        const s = i ? -1 : 1;
        const at = j(kind).add(V(0, 0, 0.03));
        const p = plug(kind);
        this.group.add(p);
        return { plug: p, jack: at, rest: V(at.x + spread, board + 0.078, at.z + 0.34), yaw: s * 0.3, out: 0, want: 0, wait: 0 };
      }) as [End, End];
      const tube = new THREE.Mesh(new THREE.BufferGeometry(), rubber);
      tube.castShadow = tube.receiveShadow = true;
      this.group.add(tube);
      return { ends, tube, radius, lane };
    };
    const floor = jacks[1]("composite").z;
    this.video = {
      composite: lead("composite", 0.026, floor + 1.02),
      s_video: lead("s_video", 0.034, floor + 1.16, -0.25),
    };
    for (const l of [lead("left", 0.026, floor + 0.96), lead("right", 0.026, floor + 0.90)]) this.lay(l);

    // 細い線は狙いにくいので、まわりごと触れるようにする
    const [a, b] = [jacks[0]("s_video"), jacks[1]("right")];
    const reach = new THREE.Mesh(new THREE.BoxGeometry(b.x - a.x + 0.16, a.y + 0.10 - board, 0.9), new THREE.MeshBasicMaterial({ visible: false }));
    reach.position.set((a.x + b.x) / 2, (board + a.y + 0.10) / 2, floor + 0.52);
    this.group.add(reach);
    const touch: Touch = {
      hint: () => (this.next() === "s_video" ? say("S 端子に差し替える", "Switch to S-Video") : say("黄色の映像端子に差し替える", "Switch to composite video")),
      off: () => !!this.swap,
      click: onClick,
    };
    for (const o of [this.group, models.tv.part("input1"), models.deck.part("output")]) touchable(o, touch);
  }

  private next(): Cable {
    return this.known === "composite" ? "s_video" : "composite";
  }

  /** もう一方の線に差し替える */
  change(): void {
    if (this.swap || this.known === undefined) return;
    const to = this.next();
    this.swap = { to, t: 0, cut: this.known === null };
    const from = this.video[to === "composite" ? "s_video" : "composite"];
    const start = this.swap.cut ? 0 : 0.85;
    from.ends.forEach((e, i) => ([e.want, e.wait] = [1, i * 0.25]));
    this.video[to].ends.forEach((e, i) => ([e.want, e.wait] = [0, start + i * 0.3]));
  }

  /** デッキ本体の状態に合わせる */
  set(cable: Cable | null): void {
    if (cable === this.known) {
      this.unsure = 0;
      return;
    }
    if (this.unsure > 0) return;
    const first = this.known === undefined;
    this.known = cable;
    // 自分で動かしている途中の知らせは、手の動きのほうが先に進んでいる
    if (this.swap) return;
    for (const k of ["composite", "s_video"] as const) {
      for (const e of this.video[k].ends) {
        e.want = k === cable ? 0 : 1;
        e.wait = 0;
        if (first) e.out = e.want;
      }
      if (first) this.lay(this.video[k]);
    }
  }

  update(dt: number): void {
    this.unsure -= dt;
    const s = this.swap;
    for (const [k, l] of Object.entries(this.video) as [Cable, Lead][]) {
      let moved = false;
      for (const e of l.ends) {
        if (e.out === e.want) continue;
        if (e.wait > 0) {
          e.wait -= dt;
          continue;
        }
        if (e.out === 0) {
          this.sfx(e.jack, false, k === "composite");
          // 片方が抜けた時点で、信号は切れる
          if (s && !s.cut) {
            s.cut = true;
            this.link.cable(null);
          }
        }
        const step = dt / MOVE;
        e.out = e.want > e.out ? Math.min(1, e.out + step) : Math.max(0, e.out - step);
        if (e.out === 0) this.sfx(e.jack, true, k === "composite");
        moved = true;
      }
      if (moved) this.lay(l);
    }
    if (s && Object.values(this.video).every((l) => l.ends.every((e) => e.out === e.want))) {
      this.link.cable(s.to);
      // 返事が届くまでのあいだも、次に押したときの行き先が分かるようにする
      this.known = s.to;
      this.unsure = SETTLE;
      this.swap = null;
    }
  }

  /** プラグの位置から、線の形を作り直す */
  private lay(l: Lead): void {
    const low = l.ends[0].rest.y - 0.078 + l.radius;
    const tails = l.ends.map((e) => {
      // まっすぐ引き抜いてから、弧を描いて台に置く
      const pull = part(e.out, 0, 0.4), drop = part(e.out, 0.35, 1);
      const p = e.jack.clone();
      p.z += 0.30 * pull;
      p.lerp(e.rest, drop);
      p.y += 0.16 * Math.sin(Math.PI * drop);
      e.plug.position.copy(p);
      e.plug.rotation.set(0.25 * Math.sin(Math.PI * drop), e.yaw * drop, 0);
      e.plug.updateMatrix();
      const back = V(0, 0, 1).applyQuaternion(e.plug.quaternion);
      return { at: p.clone().addScaledVector(back, 0.36), back };
    });
    const [a, b] = tails;
    const span = b.at.x - a.at.x;
    const down = (t: { at: THREE.Vector3; back: THREE.Vector3 }, s: number) => {
      const near = t.at.clone().addScaledVector(t.back, 0.14);
      near.y = Math.max(low, near.y - 0.02);
      const land = V(t.at.x + s * span * 0.12, low, Math.max(l.lane - 0.05, near.z + 0.06));
      return [t.at, near, near.clone().lerp(land, 0.55).addScaledVector(UP, 0.04 * Math.min(1, near.y - low)), land];
    };
    const points = [...down(a, 1), V(a.at.x + span * 0.38, low, l.lane + 0.10), V(a.at.x + span * 0.64, low, l.lane + 0.02), ...down(b, -1).reverse()];
    for (const p of points) p.y = Math.max(low, p.y);
    l.tube.geometry.dispose();
    l.tube.geometry = new THREE.TubeGeometry(new THREE.CatmullRomCurve3(points, false, "centripetal"), 72, l.radius, 10);
  }
}
