// 手で作った形 (`assets/models/*.glb`)。動く部品は名前で探すので、名前と原点を残せば、形は自由に直せる。
import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { GRAIN_ROUGH, type Grain } from "./textures.ts";

/** 向きを直した形。同じ形を使い回す部品のために、覚えておく */
const turned = new WeakMap<THREE.BufferGeometry, THREE.BufferGeometry>();

/** glTF の UV は上が 0 なので、three.js の画像に合わせて上下を返す */
function upright(g: THREE.BufferGeometry): THREE.BufferGeometry {
  const uv = g.attributes.uv;
  if (!uv) return g;
  let to = turned.get(g);
  if (!to) {
    to = g.clone();
    const flipped = uv.clone();
    for (let i = 0; i < uv.count; i++) flipped.setY(i, 1 - uv.getY(i));
    to.setAttribute("uv", flipped);
    turned.set(g, to);
    turned.set(to, to);
  }
  return to;
}

export class Model {
  private parts = new Map<string, THREE.Object3D>();

  constructor(private file: string, readonly group: THREE.Group) {
    group.traverse((o) => {
      // three.js は記号を省いた名前に変えるので、元の名前で引く
      this.parts.set(o.userData.name ?? o.name, o);
      if (!(o instanceof THREE.Mesh)) return;
      const m = o.material as THREE.MeshStandardMaterial;
      o.receiveShadow = true;
      // 印刷やガラスは影を落とさない
      o.castShadow = !m.transparent;
      for (const t of [m.map, m.normalMap, m.roughnessMap, m.metalnessMap, m.aoMap]) if (t) t.anisotropy = 8;
    });
  }

  /** 同じ形をもう 1 つ */
  copy(): Model {
    return new Model(this.file, this.group.clone());
  }

  /** 動く部品。なければ知らせて、空の部品で代える (形を直している途中でも、部屋は動く) */
  part(name: string): THREE.Object3D {
    const found = this.parts.get(name);
    if (found) return found;
    console.warn(`${this.file}: 部品「${name}」がありません`);
    const o = new THREE.Object3D();
    this.parts.set(name, o);
    this.group.add(o);
    return o;
  }

  /** 光る部品、画面、ラベルに、プログラムで動かす材質を着せる */
  dress(name: string, material: THREE.Material): THREE.Object3D {
    const o = this.part(name);
    // 子の部品 (ボタンの上のランプなど) には着せない
    const paint = (x: THREE.Object3D) => {
      if (x instanceof THREE.Mesh) {
        x.material = material;
        x.geometry = upright(x.geometry);
        x.castShadow = false;
      }
      for (const c of x.children) if (!this.named(c)) paint(c);
    };
    paint(o);
    return o;
  }

  /** 樹脂のしぼ。どのモデルにも同じ画像を使うので、GLB には入れず、材質の名前を見て足す */
  grain(name: string, { normal, rough }: Grain, scale: number): void {
    const done = new Set<THREE.Material>();
    this.group.traverse((o) => {
      if (!(o instanceof THREE.Mesh)) return;
      const m = o.material as THREE.MeshStandardMaterial;
      if (m.name.replace(/\.\d+$/, "") !== name || done.has(m)) return;
      done.add(m);
      m.normalMap = normal;
      // glTF の UV は上下が逆なので、緑も返す
      m.normalScale.set(scale, -scale);
      m.roughnessMap = rough;
      m.roughness /= GRAIN_ROUGH;
      m.needsUpdate = true;
    });
  }

  /** 部品か、材質ごとに分かれた面か */
  private named(o: THREE.Object3D): boolean {
    return o.userData.name !== undefined;
  }
}

async function load(url: string): Promise<Model> {
  const { scene } = await new GLTFLoader().loadAsync(url);
  return new Model(url.split("/").pop()!, scene);
}

const NAMES = ["tv", "lcd", "lcd_wide", "flyer", "deck", "mechanism", "cassette", "tape", "remote", "plugs", "wallbox", "shelf", "box", "parcel", "clock", "room"] as const;
const files = import.meta.glob<string>("./assets/models/*.glb", { query: "?url&no-inline", import: "default", eager: true });

/** 読み込んだ形。いくつも置くものは `copy()` して使う */
export const models = Object.fromEntries(
  await Promise.all(NAMES.map(async (n) => [n, await load(files[`./assets/models/${n}.glb`])])),
) as Record<(typeof NAMES)[number], Model>;
