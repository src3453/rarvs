// デッキとテレビをつなぐ線。どちらも前面の下側に端子があり、映像は黄色の端子か S 端子のどちらかにささっている。
// 使っていないほうの線は、台の上に置いてある。
import * as THREE from "three";
import type { Cable, Link } from "./link.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);
const UP = V(0, 1, 0);
export type Jack = Cable | "left" | "right";
/** 左からの並び */
const ROW: Jack[] = ["s_video", "composite", "left", "right"];
const NAMES: Record<Jack, string> = { s_video: "S-VIDEO", composite: "VIDEO", left: "AUDIO L", right: "AUDIO R" };

/** 端子の列の中央 (前面の上) と、端子の間隔 */
export interface Panel {
  at: THREE.Vector3;
  pitch: number;
  /** 縦に並べる */
  upright?: boolean;
}

/** 抜く・さすのにかかる時間 [秒] */
export const MOVE = 0.55;

interface End {
  plug: THREE.Group;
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

/** 端子の列とプラグを作る。できたものは `group` に入れる */
export function fittings(group: THREE.Group, grain: THREE.Texture) {
  const shell = new THREE.MeshStandardMaterial({ color: "#26272a", roughness: 0.58, bumpMap: grain, bumpScale: 0.5 });
  const chrome = new THREE.MeshStandardMaterial({ color: "#c4c7ca", roughness: 0.25, metalness: 0.9 });
  const dark = new THREE.MeshStandardMaterial({ color: "#060607", roughness: 0.8 });
  const colors: Record<string, THREE.MeshStandardMaterial> = {};
  for (const [k, c] of Object.entries({ composite: "#e0b21c", s_video: "#17181a", left: "#dcd8cc", right: "#b8281e" })) colors[k] = new THREE.MeshStandardMaterial({ color: c, roughness: 0.5 });
  const add = (g: THREE.BufferGeometry, m: THREE.Material, at: THREE.Vector3, to: THREE.Object3D = group) => {
    const o = new THREE.Mesh(g, m);
    o.position.copy(at);
    o.castShadow = o.receiveShadow = true;
    to.add(o);
    return o;
  };
  const along = (r: number, l: number, r2 = r) => new THREE.CylinderGeometry(r, r2, l, 24).rotateX(Math.PI / 2);

  // 前面に横 1 列に並べた端子と、その印刷
  const panel = ({ at: center, pitch, upright }: Panel, title: string, row: Jack[]) => {
    const [w, h] = upright ? [0.42, pitch * row.length + 0.3] : [pitch * row.length, 0.42];
    const middle = (row.length - 1) / 2;
    /** 中央から見た、`i` 番目の端子の位置 */
    const spot = (i: number) => (upright ? V(0, (middle - i) * pitch, 0) : V((i - middle) * pitch, 0, 0));
    const face = canvas(Math.round(w * 700), Math.round(h * 700), (g, cw, ch) => {
      g.clearRect(0, 0, cw, ch);
      g.fillStyle = "#c9cbce";
      g.textBaseline = "middle";
      g.textAlign = "center";
      const text = (t: string, x: number, y: number, size: number) => {
        g.font = `600 ${size}px ${PRINT}`;
        g.fillText(t, (x / w + 0.5) * cw, (0.5 - y / h) * ch);
      };
      text(title, 0, spot(0).y + 0.178, 28);
      row.forEach((k, i) => text(NAMES[k], spot(i).x, spot(i).y + 0.118, 28));
    });
    add(new THREE.PlaneGeometry(w, h), new THREE.MeshStandardMaterial({ map: face, transparent: true, roughness: 0.6 }), center.clone().add(V(0, 0, 0.003))).castShadow = false;
    const at = (k: Jack) => center.clone().add(spot(row.indexOf(k)));
    for (const k of row) {
      add(along(0.082, 0.03), k === "s_video" ? dark : colors[k], at(k).add(V(0, 0, 0.012)));
      add(along(k === "s_video" ? 0.074 : 0.046, 0.05), chrome, at(k).add(V(0, 0, 0.012)));
      add(along(k === "s_video" ? 0.062 : 0.022, 0.052), dark, at(k).add(V(0, 0, 0.013)));
      if (k === "s_video") for (const [x, y] of [[-0.028, 0.02], [0.028, 0.02], [-0.02, -0.02], [0.02, -0.02]]) add(along(0.008, 0.004), chrome, at(k).add(V(x, y, 0.040)));
    }
    return at;
  };
  // プラグ: 原点が根元まで差したときの端子の面、後ろ (+Z) から線が出る
  const plug = (kind: string): THREE.Group => {
    const g = new THREE.Group();
    const m = colors[kind];
    if (kind === "s_video") {
      add(along(0.058, 0.10), chrome, V(0, 0, 0.0), g);
      add(along(0.080, 0.20), m, V(0, 0, 0.15), g);
      add(new THREE.BoxGeometry(0.05, 0.012, 0.10), shell, V(0, 0.082, 0.15), g);
      add(along(0.028, 0.14, 0.05), m, V(0, 0, 0.31), g);
    } else {
      add(along(0.018, 0.12), chrome, V(0, 0, -0.02), g);
      add(along(0.062, 0.07), chrome, V(0, 0, 0.055), g);
      add(along(0.072, 0.20), m, V(0, 0, 0.185), g);
      for (const z of [0.13, 0.16, 0.19]) add(along(0.076, 0.012), m, V(0, 0, z), g);
      add(along(0.026, 0.12, 0.045), m, V(0, 0, 0.33), g);
    }
    group.add(g);
    return g;
  };
  const rubber = new THREE.MeshStandardMaterial({ color: "#1b1c1f", roughness: 0.55 });
  return { panel, plug, rubber };
}

export class Cables {
  readonly group = new THREE.Group();
  private video: Record<Cable, Lead>;
  /** デッキ本体から最後に聞いた状態 */
  private known: Cable | null | undefined;
  private swap: { to: Cable; t: number; cut: boolean } | null = null;

  constructor(
    private link: Link,
    tv: Panel,
    deck: Panel,
    /** 台の上面の高さ */
    board: number,
    grain: THREE.Texture,
    private sfx: (at: THREE.Vector3, into: boolean, metal: boolean) => void,
    onClick: () => void,
  ) {
    const { panel, plug, rubber } = fittings(this.group, grain);
    const jacks = [panel(tv, "INPUT 1", ROW), panel(deck, "OUTPUT", ROW)];

    const lead = (kind: Jack, radius: number, lane: number, spread = 0): Lead => {
      const ends = jacks.map((j, i): End => {
        const s = i ? -1 : 1;
        const jack = j(kind).add(V(0, 0, 0.03));
        return { plug: plug(kind), jack, rest: V(jack.x + spread, board + 0.078, jack.z + 0.34), yaw: s * 0.3, out: 0, want: 0, wait: 0 };
      }) as [End, End];
      const tube = new THREE.Mesh(new THREE.BufferGeometry(), rubber);
      tube.castShadow = tube.receiveShadow = true;
      this.group.add(tube);
      return { ends, tube, radius, lane };
    };
    const floor = deck.at.z;
    this.video = {
      composite: lead("composite", 0.026, floor + 1.02),
      s_video: lead("s_video", 0.034, floor + 1.16, -0.25),
    };
    for (const l of [lead("left", 0.026, floor + 0.96), lead("right", 0.026, floor + 0.90)]) this.lay(l);

    // 細い線は狙いにくいので、まわりごと触れるようにする
    const [a, b] = [jacks[0]("s_video"), jacks[1]("right")];
    const reach = new THREE.Mesh(new THREE.BoxGeometry(b.x - a.x + 0.16, tv.at.y + 0.10 - board, 0.9), new THREE.MeshBasicMaterial({ visible: false }));
    reach.position.set((a.x + b.x) / 2, (board + tv.at.y + 0.10) / 2, floor + 0.52);
    this.group.add(reach);
    touchable(this.group, {
      hint: () => (this.next() === "s_video" ? say("S 端子に差し替える", "Switch to S-Video") : say("黄色の映像端子に差し替える", "Switch to composite video")),
      off: () => !!this.swap,
      click: onClick,
    });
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
    if (cable === this.known) return;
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
