// 被写界深度。ピントの合う範囲から外れたものを、レンズの丸いぼけでぼかす。
//
// three.js の `dof` は、ピントの合ったものの色が後ろのぼけに滲み出し、手に持ったものと奥のものの両方には
// ピントを合わせられないので使わない。ここでは後ろのぼけと手前のぼけを別々に集め、元の絵に重ねる。
// 集めるのは縦横半分の絵で済ませる。ピントの合った所は元の絵のままなので、走査線や文字は鈍らない。
import * as THREE from "three/webgpu";
import { Fn, Loop, cos, float, int, mix, rtt, screenSize, sin, smoothstep, sqrt, uniform, uv, vec2, vec4 } from "three/tsl";

/** 1 画素あたり、まわりの何点を集めるか */
const TAPS = 64;
/** ピントから外れたときの、ぼけの増え方。大きいほど、少し外れただけで大きくぼける */
const GAIN = 1.8;
/** ピントが移る時間と、ぼけの強さが変わる時間 [秒]。先にピントが合ってから、まわりがぼけていく */
const PULL = 0.05, SOFTEN = 0.3;
/** これより小さいぼけは元の絵のまま、大きいぼけは集めた絵だけにする [画素] */
const BLEND = [0.5, 2.5];

export class Lens {
  /** ピントの合う範囲。目からの距離 */
  private near = uniform(10);
  private far = uniform(20);
  /** いちばん大きいぼけの半径。画面の高さに対する割合 */
  private size = uniform(0);
  private first = true;

  /** `near` から `far` までにピントを合わせる。手前と奥は、離れるほどぼけて、`size` で頭打ちになる */
  focus(near: number, far: number, size: number, dt: number): void {
    const step = (time: number) => (this.first ? 1 : 1 - Math.exp(-dt / time));
    const k = step(PULL), soften = step(SOFTEN);
    this.first = false;
    // 近くほど細かく効くので、距離の逆数で寄せる
    this.near.value = 1 / THREE.MathUtils.lerp(1 / this.near.value, 1 / near, k);
    this.far.value = 1 / THREE.MathUtils.lerp(1 / this.far.value, 1 / far, k);
    this.size.value = THREE.MathUtils.lerp(this.size.value, size, soften);
  }

  /** `drawn` をぼかす。`viewZ` は、その画素の奥行き (前が負) */
  blur(drawn: THREE.TextureNode, viewZ: THREE.Node<"float">) {
    // ぼけの半径。後ろが正、手前が負
    const z = viewZ.negate().max(0.01);
    const away = this.far.div(z).oneMinus().max(0).sub(this.near.div(z).sub(1).max(0));
    const spread = away.mul(GAIN).clamp(-1, 1).mul(this.size);

    const half = rtt(vec4(drawn.sample(uv()).rgb, spread), null, null, { resolutionScale: 0.5, depthBuffer: false });
    /** 円の中に、同じ密度で散らした点 */
    const around = (i: any) => {
      const angle = float(i).mul(2.39996323).toConst();
      const r = sqrt(float(i).add(0.5).div(TAPS)).mul(this.size).toConst();
      const at = vec2(cos(angle), sin(angle)).mul(r).mul(vec2(screenSize.y.div(screenSize.x), 1));
      return { r, tap: half.sample(uv().add(at)).toConst() };
    };
    const loop = { start: int(0), end: int(TAPS), type: "int", condition: "<" } as const;

    // 後ろ: ピントの合ったものと手前のものは混ぜない
    const behind = Fn(() => {
      const edge = float(0.5).div(screenSize.y).toConst();
      const here = half.sample(uv()).toConst();
      const mine = here.a.max(0).toConst();
      const sum = vec4(here.rgb, 1).toVar();
      Loop(loop, ({ i }) => {
        const { r, tap } = around(i);
        sum.addAssign(vec4(tap.rgb, 1).mul(smoothstep(r.sub(edge), r.add(edge), tap.a.min(mine))).mul(tap.a.greaterThan(0).select(1, 0)));
      });
      // ピントの合った所の色は、拡大するときに隣へ漏れないように除く
      return vec4(sum.rgb.div(sum.a), 1).mul(here.a.greaterThan(0).select(1, 0));
    })();

    // 手前: 自分の輪郭の外まで広がる。1 点の明るさは、その点のぼけの広さで薄まる
    const front = Fn(() => {
      const edge = float(0.5).div(screenSize.y).toConst();
      const sum = vec4(0).toVar();
      Loop(loop, ({ i }) => {
        const { r, tap } = around(i);
        const c = tap.a.negate().max(0).toConst();
        const thin = this.size.div(c.max(edge)).pow(2).div(TAPS);
        const seen = smoothstep(BLEND[0], BLEND[1], c.mul(screenSize.y).mul(2));
        sum.addAssign(vec4(tap.rgb, 1).mul(smoothstep(r.sub(edge), r.add(edge), c)).mul(thin).mul(seen));
      });
      // 輪郭の内側に元の絵が残らないように、半分で覆いきる
      return vec4(sum.rgb.div(sum.a.max(1e-4)), 1).mul(sum.a.mul(2).min(1));
    })();

    const options = { resolutionScale: 0.5, depthBuffer: false };
    const back = rtt(behind, null, null, options), fore = rtt(front, null, null, options);
    // 点の並びが縞に見えないように、隣の画素とならしながら拡大する (`screenSize` は元の絵の大きさ)
    const smooth = (from: typeof back) => {
      const d = vec2(1).div(screenSize).toConst();
      const at = (x: number, y: number) => from.sample(uv().add(d.mul(vec2(x, y))));
      return at(1, 1).add(at(-1, 1)).add(at(1, -1)).add(at(-1, -1)).div(4).toConst();
    };
    return Fn(() => {
      const sharp = drawn.sample(uv()).rgb;
      const b = smooth(back), f = smooth(fore);
      const soft = smoothstep(BLEND[0], BLEND[1], spread.mul(screenSize.y)).mul(smoothstep(0, 0.25, b.a));
      const far = mix(sharp, b.rgb.div(b.a.max(1e-4)), soft);
      return vec4(far.mul(f.a.oneMinus()).add(f.rgb), 1);
    })();
  }
}
