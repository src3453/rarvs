// 指したものの縁。そのものだけをもう一度描き、部屋の奥行きと比べて、見えているところの縁を取り出す。
import * as THREE from "three/webgpu";
import { Fn, float, pass, screenUV, uniform, vec2 } from "three/tsl";

/** 縁を取るものだけを描くためのレイヤー */
const LAYER = 5;
/** 縁の太さの半分 [CSS の画素] */
const WIDTH = 1.6;
/** 部屋の奥行きとの差がこれより小さければ、隠れていないとみなす */
const SLACK = 0.02;

export class Edge {
  private only: THREE.PassNode;
  private lit = new Set<THREE.Object3D>();
  private texel = uniform(new THREE.Vector2());
  /** 縁の濃さ (0-1) */
  readonly strength: THREE.Node<"float">;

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
    this.strength = Fn(() => {
      const inside = float(0).toVar();
      for (let i = 0; i < 8; i++) {
        const a = ((i + 0.5) / 8) * Math.PI * 2;
        const at = screenUV.add(this.texel.mul(vec2(Math.cos(a), Math.sin(a))));
        const d = mine.sample(at).r.toConst();
        inside.addAssign(d.lessThan(1).and(away(d).lessThan(away(all.sample(at).r).add(SLACK))).select(1, 0));
      }
      // 内と外が半々のところが、いちばん濃い
      return inside.div(4).sub(1).abs().oneMinus();
    })() as unknown as THREE.Node<"float">;
  }

  mark(objects: THREE.Object3D[]): void {
    const now = new Set<THREE.Object3D>();
    for (const o of objects) o.traverse((x) => now.add(x));
    for (const o of this.lit) if (!now.has(o)) o.layers.disable(LAYER);
    for (const o of now) o.layers.enable(LAYER);
    this.lit = now;
  }

  update(width: number, height: number): void {
    this.texel.value.set(WIDTH / width, WIDTH / height);
  }
}
