// 目の慣れ (自動露出)。画面の明るさを測り、露出をゆっくり合わせる。
// 測るのも合わせるのも GPU の中で済ませ、画素を読み戻して描画を待たせることはしない。
import * as THREE from "three/webgpu";
import { Fn, If, Loop, exp, exp2, float, int, ivec2, log2, mix, select, texture, uniform, uv, vec2, vec3, vec4 } from "three/tsl";

/** 露出を変えない明るさ。夜に灯りをつけた部屋の平均に合わせてある */
const NORMAL = 0.04;
/** 明るさの違いを、どこまで打ち消すか。1 なら昼も夜も同じ明るさになる。暗い側は、夜が暗いまま残るように弱くする */
const ADAPT = { bright: 0.5, dark: 0.22 };
/** 露出の下限と上限 */
const RANGE = [0.6, 1.7];
/** 慣れるまでの時間 [秒]。まぶしさにはすぐ、暗さにはゆっくり慣れる */
const TO_BRIGHT = 0.45, TO_DARK = 2.2;

/** 明るさを測る升目 */
const GRID = { w: 32, h: 18 };

const small = (w: number, h: number) =>
  new THREE.RenderTarget(w, h, { type: THREE.HalfFloatType, minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter, depthBuffer: false });

export class Eye {
  private meter = small(GRID.w, GRID.h);
  /** 今と、1 つ前の露出 (2 を底とする対数) */
  private now = small(1, 1);
  private before = small(1, 1);
  private dt = uniform(0);
  private first = uniform(1);
  private scene = texture(new THREE.Texture());
  private last = texture(this.before.texture);
  private current = texture(this.now.texture);
  private quad = new THREE.QuadMesh(new THREE.NodeMaterial());
  private measure = new THREE.NodeMaterial();
  private follow = new THREE.NodeMaterial();

  /** 画面に掛ける明るさ */
  readonly exposure = exp2(this.current.load(ivec2(0, 0)).r);

  constructor() {
    // 升目ごとに明るさの対数をとる。小さな光る点に引っぱられないように、対数で平均する
    this.measure.fragmentNode = Fn(() => {
      const sum = float(0).toVar();
      Loop({ start: int(0), end: int(36), type: "int", condition: "<" }, ({ i }) => {
        const cell = vec2(float(i.mod(int(6))), float(i.div(int(6)))).sub(2.5).div(6);
        const c = this.scene.sample(uv().add(cell.div(vec2(GRID.w, GRID.h)))).level(int(0)).rgb;
        sum.addAssign(log2(c.dot(vec3(0.2126, 0.7152, 0.0722)).clamp(0.0005, 16)));
      });
      return vec4(sum.div(36), 0, 0, 1);
    })();

    // 見ている真ん中を重く平均し、前の露出 (対数) から少しずつ近づける
    const meter = texture(this.meter.texture);
    this.follow.fragmentNode = Fn(() => {
      const sum = float(0).toVar(), all = float(0).toVar();
      Loop({ start: int(0), end: int(GRID.w * GRID.h), type: "int", condition: "<" }, ({ i }) => {
        const at = ivec2(i.mod(int(GRID.w)), i.div(int(GRID.w))).toConst();
        const d = vec2(at).add(0.5).div(vec2(GRID.w, GRID.h)).sub(0.5).toConst();
        const w = exp(d.dot(d).mul(-4)).toConst();
        sum.addAssign(w.mul(meter.load(at).r));
        all.addAssign(w);
      });
      const off = log2(float(NORMAL)).sub(sum.div(all)).toConst();
      const want = off.mul(select(off.lessThan(0), float(ADAPT.bright), float(ADAPT.dark))).clamp(Math.log2(RANGE[0]), Math.log2(RANGE[1])).toConst();
      const before = this.last.load(ivec2(0, 0)).r.toConst();
      const to = want.toVar();
      If(this.first.equal(0), () => {
        const time = select(want.lessThan(before), float(TO_BRIGHT), float(TO_DARK));
        to.assign(mix(before, want, exp(this.dt.negate().div(time)).oneMinus()));
      });
      return vec4(to, 0, 0, 1);
    })();
  }

  /** 描き終えた部屋 (露出を掛ける前) を見て、次のコマの露出を決める */
  look(renderer: THREE.WebGPURenderer, scene: THREE.Texture, dt: number): void {
    [this.now, this.before] = [this.before, this.now];
    this.scene.value = scene;
    this.last.value = this.before.texture;
    this.current.value = this.now.texture;
    this.dt.value = dt;
    const target = renderer.getRenderTarget();
    for (const [material, to] of [[this.measure, this.meter], [this.follow, this.now]] as const) {
      this.quad.material = material;
      renderer.setRenderTarget(to);
      this.quad.render(renderer);
    }
    renderer.setRenderTarget(target);
    this.first.value = 0;
  }
}
