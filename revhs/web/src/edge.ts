// 指したもののハイライト。そのものだけをもう一度描き、部屋の奥行きと比べて、見えているところと、その縁を取り出す。
import * as THREE from "three/webgpu";
import { Fn, float, pass, screenUV, uniform, vec2 } from "three/tsl";

/** 縁を取るものだけを描くためのレイヤー */
const LAYER = 5;
/** 縁の太さの半分 [CSS の画素] */
const WIDTH = 1.6;
/** 部屋の奥行きとの差がこれより小さければ、隠れていないとみなす */
const SLACK = 0.02;
/** 明滅の 1 周の長さ [秒] */
const PERIOD = 2.8;
/** 動きを減らす設定の OS では、明滅させずにこの明るさで止める (0-1) */
const STILL = 0.5;

const OFF = "revhs-highlight-off";
let wanted = localStorage.getItem(OFF) === null;

/** 指したものを光らせるか。選んだものはブラウザに残す */
export const highlight = {
  get on(): boolean {
    return wanted;
  },
  set on(on: boolean) {
    wanted = on;
    if (on) localStorage.removeItem(OFF);
    else localStorage.setItem(OFF, "1");
  },
};

export class Edge {
  private only: THREE.PassNode;
  private lit = new Set<THREE.Object3D>();
  private texel = uniform(new THREE.Vector2());
  private pulse = uniform(0);
  private age = 0;
  private calm = matchMedia("(prefers-reduced-motion: reduce)");
  /** 縁の濃さ (0-1) */
  readonly strength: THREE.Node<"float">;
  /** 面の光の強さ (0-1)。ゆっくり明滅する */
  readonly glow: THREE.Node<"float">;

  constructor(scene: THREE.Scene, camera: THREE.PerspectiveCamera, room: THREE.PassNode, samples: number) {
    // 部屋と同じ細かさで描き、奥行きを同じ位置で比べる
    this.only = pass(scene, camera, { samples });
    const layers = new THREE.Layers();
    layers.set(LAYER);
    this.only.setLayers(layers);
    this.only.overrideMaterial = new THREE.MeshBasicNodeMaterial();
    // 何も指していなければ描かない。指すのをやめたときは、1 度だけ描いて消す
    const draw = this.only.updateBefore.bind(this.only);
    let empty = false;
    this.only.updateBefore = (frame) => {
      if (empty && !this.lit.size) return;
      empty = !this.lit.size;
      return draw(frame);
    };
    const mine: any = this.only.getTextureNode("depth"), all: any = room.getTextureNode("depth");
    // 奥行きの値を、目からの距離に直す
    const { near, far } = camera;
    const away = (d: any) => float(near * far).div(float(far).sub(d.mul(far - near)));
    /** その画素に、指したものが隠れずに見えていれば 1 */
    const visible = (at: any) => {
      const d = mine.sample(at).r.toConst();
      return d.lessThan(1).and(away(d).lessThan(away(all.sample(at).r).add(SLACK))).select(1, 0);
    };
    this.strength = Fn(() => {
      const inside = float(0).toVar();
      for (let i = 0; i < 8; i++) {
        const a = ((i + 0.5) / 8) * Math.PI * 2;
        inside.addAssign(visible(screenUV.add(this.texel.mul(vec2(Math.cos(a), Math.sin(a))))));
      }
      // 内と外が半々のところが、いちばん濃い
      return inside.div(4).sub(1).abs().oneMinus();
    })() as unknown as THREE.Node<"float">;
    this.glow = Fn(() => float(visible(screenUV)).mul(this.pulse))() as unknown as THREE.Node<"float">;
  }

  mark(objects: THREE.Object3D[]): void {
    const now = new Set<THREE.Object3D>();
    if (highlight.on) for (const o of objects) o.traverse((x) => now.add(x));
    // 別のものを指したら、暗いところから光り始める
    if (now.size !== this.lit.size || [...now].some((o) => !this.lit.has(o))) this.age = 0;
    for (const o of this.lit) if (!now.has(o)) o.layers.disable(LAYER);
    for (const o of now) o.layers.enable(LAYER);
    this.lit = now;
  }

  update(width: number, height: number, dt: number): void {
    this.age = (this.age + dt) % PERIOD;
    this.pulse.value = this.calm.matches ? STILL : 0.5 - 0.5 * Math.cos((this.age / PERIOD) * Math.PI * 2);
    this.texel.value.set(WIDTH / width, WIDTH / height);
  }
}
