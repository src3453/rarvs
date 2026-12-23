// デッキの中身: 回転ドラム、ガイドポスト、テープの通り道 (M ローディング)、キャプスタン。
//
// 装填のときは 2 本のポストがカセットの口からテープを引き出し、ドラムの手前の面に巻き付ける。
// 形はポストの位置から毎回求めるので、途中で止めても、戻しても、テープはつながったままになる。
import * as THREE from "three";
import { TAPE } from "./cassette.ts";

const DRUM = { x: 0, z: -1.27, r: 0.31 };
const TAPE_HEIGHT = 0.127;
const POINTS = 96;

type P = [number, number];

const mix = (a: number, b: number, t: number) => a + (b - a) * t;
const ease = (t: number) => t * t * (3 - 2 * t);

/** 点から円への接点のうち、手前 (+Z) を通るほう */
function tangent(p: P): number {
  const dx = p[0] - DRUM.x, dz = p[1] - DRUM.z;
  const d = Math.max(DRUM.r * 1.0001, Math.hypot(dx, dz));
  const base = Math.atan2(dz, dx);
  const off = Math.acos(DRUM.r / d);
  const a = Math.sin(base + off) > Math.sin(base - off) ? base + off : base - off;
  return (a + 4 * Math.PI) % (2 * Math.PI);
}

/** カセットの中心を原点とした、装填の量 `s` でのテープの通り道 */
function path(s: number): P[] {
  const k = ease(s);
  const mouth = -TAPE.d / 2 + 0.05;
  const post = (side: number): P => {
    // まずまっすぐ出て、ドラムの脇を回り込む
    const out = Math.min(1, k * 1.6);
    return [side * mix(0.16, 0.44, ease(out)), mix(mouth, DRUM.z - 0.40, k)];
  };
  const l = post(-1), r = post(1);
  const out: P[] = [[-0.82, mouth]];
  out.push([mix(-0.4, -0.72, k), mix(mouth, mouth - 0.34, k)]);
  out.push(l);
  if (l[1] < DRUM.z + DRUM.r) {
    const a = tangent(l), b = tangent(r);
    if (a > b) for (let i = 0; i <= 20; i++) {
      const t = mix(a, b, i / 20);
      out.push([DRUM.x + DRUM.r * 1.03 * Math.cos(t), DRUM.z + DRUM.r * 1.03 * Math.sin(t)]);
    }
  }
  out.push(r);
  // 音声ヘッドとキャプスタン
  out.push([mix(0.4, 0.66, k), mix(mouth, mouth - 0.52, k)]);
  out.push([mix(0.6, 0.78, k), mix(mouth, mouth - 0.18, k)]);
  out.push([0.82, mouth]);
  return out;
}

/** 折れ線を等間隔の点に直す */
function resample(p: P[], n: number): P[] {
  const at = [0];
  for (let i = 1; i < p.length; i++) at.push(at[i - 1] + Math.hypot(p[i][0] - p[i - 1][0], p[i][1] - p[i - 1][1]));
  const total = at[at.length - 1];
  let j = 1;
  return Array.from({ length: n }, (_, i) => {
    const d = (total * i) / (n - 1);
    while (j < p.length - 1 && at[j] < d) j++;
    const t = (d - at[j - 1]) / Math.max(1e-6, at[j] - at[j - 1]);
    return [mix(p[j - 1][0], p[j][0], t), mix(p[j - 1][1], p[j][1], t)];
  });
}

export class Mechanism {
  readonly group = new THREE.Group();
  private drum = new THREE.Group();
  private posts: THREE.Group[] = [];
  private capstan: THREE.Mesh;
  private pinch: THREE.Group;
  private ribbon: THREE.Mesh;
  private shown = -1;

  constructor() {
    const steel = new THREE.MeshStandardMaterial({ color: "#b9bdc2", roughness: 0.24, metalness: 0.95 });
    const plate = new THREE.MeshStandardMaterial({ color: "#5f6468", roughness: 0.42, metalness: 0.85 });
    const dark = new THREE.MeshStandardMaterial({ color: "#1c1e20", roughness: 0.6 });
    const rubber = new THREE.MeshStandardMaterial({ color: "#141414", roughness: 0.9 });
    const brass = new THREE.MeshStandardMaterial({ color: "#b08d4a", roughness: 0.35, metalness: 0.9 });
    const add = (g: THREE.BufferGeometry, m: THREE.Material, x: number, y: number, z: number, to: THREE.Object3D = this.group) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };

    // シャーシ
    add(new THREE.BoxGeometry(2.25, 0.04, 2.35), plate, 0, -0.20, -0.66);
    for (const s of [-1, 1]) {
      // ポストの走る溝
      const slot = add(new THREE.BoxGeometry(0.10, 0.01, 1.26), dark, s * 0.34, -0.176, -1.08);
      slot.rotation.y = s * -0.16;
      add(new THREE.CylinderGeometry(0.035, 0.035, 0.03, 12), brass, s * 0.98, -0.17, -1.68);
      add(new THREE.CylinderGeometry(0.035, 0.035, 0.03, 12), brass, s * 0.98, -0.17, 0.36);
    }

    // ヘッドドラム (少し傾いている)。上半分だけが回る
    const tilt = new THREE.Group();
    tilt.position.set(DRUM.x, 0, DRUM.z);
    tilt.rotation.z = 0.10;
    this.group.add(tilt);
    add(new THREE.CylinderGeometry(DRUM.r, DRUM.r + 0.01, 0.17, 72), steel, 0, -0.095, 0, tilt);
    tilt.add(this.drum);
    add(new THREE.CylinderGeometry(DRUM.r, DRUM.r, 0.165, 72), steel, 0, 0.085, 0, this.drum);
    add(new THREE.CylinderGeometry(0.17, 0.17, 0.05, 36), dark, 0, 0.18, 0, this.drum);
    add(new THREE.CylinderGeometry(0.05, 0.05, 0.05, 20), brass, 0, 0.21, 0, this.drum);
    for (let i = 0; i < 4; i++) {
      const a = (i * Math.PI) / 2;
      // 4 つのビデオヘッドと、止めねじ
      add(new THREE.BoxGeometry(0.03, 0.03, 0.05), brass, Math.cos(a) * (DRUM.r - 0.012), 0.02, Math.sin(a) * (DRUM.r - 0.012), this.drum).rotation.y = -a;
      add(new THREE.CylinderGeometry(0.018, 0.018, 0.012, 10), brass, Math.cos(a + 0.6) * 0.235, 0.172, Math.sin(a + 0.6) * 0.235, this.drum);
    }

    for (let i = 0; i < 2; i++) {
      const p = new THREE.Group();
      add(new THREE.CylinderGeometry(0.03, 0.03, 0.22, 16), steel, 0, 0, 0, p);
      add(new THREE.CylinderGeometry(0.046, 0.046, 0.025, 16), steel, 0, 0.09, 0, p);
      add(new THREE.CylinderGeometry(0.046, 0.046, 0.025, 16), steel, 0, -0.09, 0, p);
      add(new THREE.BoxGeometry(0.14, 0.05, 0.16), brass, 0, -0.14, 0, p);
      this.group.add(p);
      this.posts.push(p);
    }

    // 固定ヘッド (音声・コントロール) と、キャプスタン・ピンチローラー
    add(new THREE.BoxGeometry(0.12, 0.2, 0.09), steel, 0.71, -0.02, -1.03).rotation.y = -0.9;
    add(new THREE.BoxGeometry(0.10, 0.2, 0.09), steel, -0.80, -0.02, -0.83).rotation.y = 0.7;
    this.capstan = add(new THREE.CylinderGeometry(0.022, 0.022, 0.32, 16), steel, 0.815, 0.0, -0.66);
    this.pinch = new THREE.Group();
    add(new THREE.CylinderGeometry(0.10, 0.10, 0.17, 28), rubber, 0, 0, 0, this.pinch);
    add(new THREE.CylinderGeometry(0.035, 0.035, 0.19, 14), brass, 0, 0, 0, this.pinch);
    this.group.add(this.pinch);

    // 基板と平たい線
    const board = new THREE.MeshStandardMaterial({ color: "#254a34", roughness: 0.6 });
    add(new THREE.BoxGeometry(1.55, 0.03, 2.5), board, 2.0, -0.20, -0.72);
    for (let i = 0; i < 26; i++) {
      const r = (n: number) => ((Math.sin(i * 127.1 + n * 311.7) * 43758.5) % 1 + 1) % 1;
      const [x, z] = [1.38 + r(1) * 1.25, -1.85 + r(2) * 2.2];
      if (i % 3 === 0) add(new THREE.CylinderGeometry(0.05, 0.05, 0.12 + 0.1 * r(3), 14), i % 2 ? brass : dark, x, -0.10, z);
      else add(new THREE.BoxGeometry(0.12 + 0.24 * r(4), 0.05, 0.10 + 0.14 * r(5)), dark, x, -0.16, z);
    }
    add(new THREE.BoxGeometry(0.62, 0.42, 0.7), plate, 2.42, 0.0, -1.55);

    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(new Float32Array(POINTS * 2 * 3), 3));
    g.setAttribute("normal", new THREE.BufferAttribute(new Float32Array(POINTS * 2 * 3), 3));
    const index: number[] = [];
    for (let i = 0; i < POINTS - 1; i++) index.push(i * 2, i * 2 + 1, i * 2 + 2, i * 2 + 2, i * 2 + 1, i * 2 + 3);
    g.setIndex(index);
    this.ribbon = new THREE.Mesh(g, new THREE.MeshStandardMaterial({ color: "#2a1a12", roughness: 0.22, metalness: 0.35, side: THREE.DoubleSide }));
    this.ribbon.frustumCulled = false;
    this.group.add(this.ribbon);
    this.thread(0, false);
  }

  /** テープを `s` (0..1) だけ引き出した形にする */
  thread(s: number, loaded: boolean): void {
    this.ribbon.visible = loaded;
    if (Math.abs(s - this.shown) < 1e-4) return;
    this.shown = s;
    const line = path(s);
    const pts = resample(line, POINTS);
    const pos = this.ribbon.geometry.attributes.position as THREE.BufferAttribute;
    const nor = this.ribbon.geometry.attributes.normal as THREE.BufferAttribute;
    pts.forEach(([x, z], i) => {
      const [ax, az] = pts[Math.max(0, i - 1)], [bx, bz] = pts[Math.min(POINTS - 1, i + 1)];
      const d = Math.hypot(bx - ax, bz - az) || 1;
      // ドラムの傾きに沿わせる
      const lean = 0.10 * x * ease(s) * Math.exp(-((z - DRUM.z) ** 2) * 3);
      for (const [k, y] of [[0, TAPE_HEIGHT / 2], [1, -TAPE_HEIGHT / 2]]) {
        pos.setXYZ(i * 2 + k, x, y + lean, z);
        nor.setXYZ(i * 2 + k, -(bz - az) / d, 0, (bx - ax) / d);
      }
    });
    pos.needsUpdate = nor.needsUpdate = true;
    const k = ease(s);
    [line[2], line[line.length - 4]].forEach(([x, z], i) => this.posts[i].position.set(x + (i ? 1 : -1) * 0.03 * k, 0, z - 0.032));
    // 巻き終えると、ピンチローラーがキャプスタンに押し当てられる
    const press = ease(Math.max(0, (s - 0.8) / 0.2));
    this.pinch.position.set(mix(1.02, 0.925, press), 0, mix(-0.42, -0.66, press));
  }

  spin(drum: number, distance: number): void {
    this.drum.rotation.y -= drum;
    this.capstan.rotation.y += distance / 0.022;
    this.pinch.rotation.y -= distance / 0.10;
  }
}
