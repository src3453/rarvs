// デッキとテレビをつなぐ線。両方の横に端子箱があり、映像は黄色の端子か S 端子のどちらかにささっている。
// 使っていないほうの線は、台の上に置いてある。
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import type { Cable, Link } from "./link.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);
const UP = V(0, 1, 0);
/** 端子箱の大きさと、端子の高さ (箱の下から) */
const BOX = { w: 0.6, h: 0.98, d: 0.9 };
const ROW = { s_video: 0.80, composite: 0.58, left: 0.36, right: 0.14 };
/** 抜く・さすのにかかる時間 [秒] */
const MOVE = 0.55;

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

const ease = (t: number) => t * t * (3 - 2 * t);
const part = (t: number, a: number, b: number) => ease(Math.min(1, Math.max(0, (t - a) / (b - a))));

export class Cables {
  readonly group = new THREE.Group();
  private video: Record<Cable, Lead>;
  /** デッキ本体から最後に聞いた状態 */
  private known: Cable | null | undefined;
  private swap: { to: Cable; t: number; cut: boolean } | null = null;

  /** `tv` と `deck` は、それぞれの端子箱の手前の面の下の中央 */
  constructor(
    private link: Link,
    tv: THREE.Vector3,
    deck: THREE.Vector3,
    grain: THREE.Texture,
    private sfx: (at: THREE.Vector3, into: boolean, metal: boolean) => void,
    onClick: () => void,
  ) {
    const shell = new THREE.MeshStandardMaterial({ color: "#26272a", roughness: 0.58, bumpMap: grain, bumpScale: 0.5 });
    const chrome = new THREE.MeshStandardMaterial({ color: "#c4c7ca", roughness: 0.25, metalness: 0.9 });
    const dark = new THREE.MeshStandardMaterial({ color: "#060607", roughness: 0.8 });
    const colors: Record<string, THREE.MeshStandardMaterial> = {};
    for (const [k, c] of Object.entries({ composite: "#e0b21c", s_video: "#17181a", left: "#dcd8cc", right: "#b8281e" })) colors[k] = new THREE.MeshStandardMaterial({ color: c, roughness: 0.5 });
    const add = (g: THREE.BufferGeometry, m: THREE.Material, at: THREE.Vector3, to: THREE.Object3D = this.group) => {
      const o = new THREE.Mesh(g, m);
      o.position.copy(at);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };
    const along = (r: number, l: number, r2 = r) => new THREE.CylinderGeometry(r, r2, l, 24).rotateX(Math.PI / 2);

    // 端子箱。`side` は端子を寄せる側 (線の通る中央寄り)
    const jackX = 0.15;
    const panel = (base: THREE.Vector3, side: number, title: string) => {
      add(new RoundedBoxGeometry(BOX.w, BOX.h, BOX.d, 3, 0.03), shell, base.clone().add(V(0, BOX.h / 2, -BOX.d / 2)));
      const face = canvas(384, 627, (g, w, h) => {
        g.clearRect(0, 0, w, h);
        g.fillStyle = "#c9cbce";
        g.textBaseline = "middle";
        g.textAlign = "center";
        const x = w / 2 - side * w * 0.21;
        const text = (t: string, y: number, size: number) => {
          g.font = `600 ${size}px ${PRINT}`;
          g.fillText(t, x, h * (1 - y / BOX.h));
        };
        text(title, 0.92, 34);
        text("S-VIDEO", ROW.s_video, 40);
        text("VIDEO", ROW.composite, 40);
        text("L", ROW.left, 44);
        text("R", ROW.right, 44);
        text("AUDIO", (ROW.left + ROW.right) / 2, 32);
      });
      add(new THREE.PlaneGeometry(BOX.w, BOX.h), new THREE.MeshStandardMaterial({ map: face, transparent: true, roughness: 0.6 }), base.clone().add(V(0, BOX.h / 2, 0.003))).castShadow = false;
      const at = (row: number) => base.clone().add(V(side * jackX, row, 0));
      for (const [k, row] of Object.entries(ROW)) {
        add(along(0.082, 0.03), k === "s_video" ? dark : colors[k], at(row).add(V(0, 0, 0.012)));
        add(along(k === "s_video" ? 0.074 : 0.046, 0.05), chrome, at(row).add(V(0, 0, 0.012)));
        add(along(k === "s_video" ? 0.062 : 0.022, 0.052), dark, at(row).add(V(0, 0, 0.013)));
        if (k === "s_video") for (const [x, y] of [[-0.028, 0.02], [0.028, 0.02], [-0.02, -0.02], [0.02, -0.02]]) add(along(0.008, 0.004), chrome, at(row).add(V(x, y, 0.040)));
      }
      return at;
    };
    const jacks = [panel(tv, 1, "INPUT"), panel(deck, -1, "OUTPUT")];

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
      this.group.add(g);
      return g;
    };
    const rubber = new THREE.MeshStandardMaterial({ color: "#1b1c1f", roughness: 0.55 });
    const lead = (kind: string, row: number, radius: number, lane: number, spread: number): Lead => {
      const ends = jacks.map((j, i): End => {
        const s = i ? -1 : 1;
        const jack = j(row).add(V(0, 0, 0.03));
        return { plug: plug(kind), jack, rest: V(jack.x + s * spread, tv.y - 0.04 + 0.078, jack.z + 0.34), yaw: s * 0.5, out: 0, want: 0, wait: 0 };
      }) as [End, End];
      const tube = new THREE.Mesh(new THREE.BufferGeometry(), rubber);
      tube.castShadow = tube.receiveShadow = true;
      this.group.add(tube);
      return { ends, tube, radius, lane };
    };
    const floor = deck.z;
    this.video = {
      composite: lead("composite", ROW.composite, 0.026, floor + 1.02, -0.04),
      s_video: lead("s_video", ROW.s_video, 0.034, floor + 1.16, 0.12),
    };
    for (const l of [lead("left", ROW.left, 0.026, floor + 0.96, 0), lead("right", ROW.right, 0.026, floor + 0.90, 0)]) this.lay(l);

    // 細い線は狙いにくいので、まわりごと触れるようにする
    const [a, b] = [jacks[0](0), jacks[1](0)];
    const reach = new THREE.Mesh(new THREE.BoxGeometry(b.x - a.x + 0.4, 1.0, 1.35), new THREE.MeshBasicMaterial({ visible: false }));
    reach.position.set((a.x + b.x) / 2, tv.y + 0.48, floor + 0.62);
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
