// 管面に当たる電子ビームの計算。Andrew Duffey 氏の crt-beans (MIT) の slang シェーダーを、three.js のシェーダー (TSL。WebGPU と WebGL 2 の両方で動く) に移したもの。
//   https://github.com/libretro/slang-shaders/tree/master/crt/shaders/crt-beans
//   著作権表示とライセンス文は THIRD_PARTY_NOTICES.md にある。
//
// 元との違い:
// - 横の走査の結果 (明るさと太さ) を整数に詰めず、2 枚のテクスチャに分ける。テレビに寄っても横の補間が効く
// - 縦の積分とグリルは、平らな画面ではなく部屋に置いた管面の上で、画素ごとの細かさを測って計算する
// - 2 つのフィールドを同じ位置の走査線に重ねる。交互にずらすと、目の中で平均されて走査線が見えなくなる
import * as THREE from "three/webgpu";
import {
  Fn, Loop, cos, dFdx, dFdy, float, floor, ceil, int, length, max, min, mix, outputStruct, pow, property, smoothstep, sqrt, texture, uniform, uv, vec2, vec3, vec4,
} from "three/tsl";

type Float = THREE.Node<"float">;
type Vec2 = THREE.Node<"vec2">;
type Vec3 = THREE.Node<"vec3">;

/** ビームの太さの上限 (走査線の間隔が 1) と、上限に対する下限の割合 */
const MAX_SPOT = 0.7;
const MIN_SPOT = 0.5;
/** にじみを計算する細かさと、広がり (画面の高さに対する割合) */
const GLOW = { w: 128, h: 96, sigma: 0.05 };

/** k(u) = 1 - 3u² + 2|u|³ の不定積分。k は -1..1 で 1 になる山 */
const primitive = Fn(([u]: [Vec3]) => u.mul(u.mul(u).mul(u.abs().mul(0.5).sub(1)).add(1)));
/** ビームの山を、`from` から `to` まで積分する */
const between = (from: Float, to: Float, width: Vec3) => primitive(vec3(to).div(width).clamp(-1, 1)).sub(primitive(vec3(from).div(width).clamp(-1, 1)));

const target = (w: number, h: number, count = 1) =>
  new THREE.RenderTarget(w, h, { count, type: THREE.HalfFloatType, minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter, depthBuffer: false });

/**
 * 映像が届くか、テレビの文字が変わるたびに、管面のシェーダーが読むテクスチャを作る。
 * 絵の座標は、どれも左上が (0, 0)
 */
export class Beam {
  private lines = target(1, 1, 2);
  private small = [target(GLOW.w, GLOW.h), target(GLOW.w, GLOW.h)];
  private quad = new THREE.QuadMesh(new THREE.NodeMaterial());
  private frame = texture(new THREE.Texture());
  private osd = texture(new THREE.Texture());
  private size = uniform(new THREE.Vector2(1, 1));
  private from = texture(this.small[0].texture);
  private step = uniform(new THREE.Vector2());
  private energy = texture(this.lines.textures[0]);
  private width = texture(this.lines.textures[1]);
  private glowing = texture(this.small[0].texture);
  private beam = new THREE.NodeMaterial();
  private shrink = new THREE.NodeMaterial();
  private blur = new THREE.NodeMaterial();

  constructor() {
    this.beam.fragmentNode = this.sweep();
    // にじみの下ごしらえ: 小さくする
    this.shrink.fragmentNode = Fn(() => {
      const c = vec3(0).toVar();
      for (const j of [-1, 0, 1]) for (const i of [-1, 0, 1]) c.addAssign(this.energy.sample(uv().add(vec2(i / (GLOW.w * 3), j / (GLOW.h * 3)))).rgb);
      return vec4(c.div(9), 1);
    })();
    // ガウスぼかし。2 画素を 1 回の補間で読む
    this.blur.fragmentNode = Fn(() => {
      const s = GLOW.sigma * GLOW.h;
      const c = this.from.sample(uv()).rgb.toVar();
      let sum = 1;
      for (let i = 1; i < s * 3; i += 2) {
        const a = Math.exp((-i * i) / (2 * s * s)), b = Math.exp((-(i + 1) * (i + 1)) / (2 * s * s)), w = a + b;
        const at = this.step.mul(i + b / w);
        c.addAssign(this.from.sample(uv().add(at)).rgb.add(this.from.sample(uv().sub(at)).rgb).mul(w));
        sum += 2 * w;
      }
      return vec4(c.div(sum), 1);
    })();
  }

  /** 横の走査: 明るいほど太いビームを、走査線に沿って重ねる。明るさと太さの 2 枚に書く */
  private sweep() {
    const least = MAX_SPOT * MIN_SPOT;
    // 届いた映像に、テレビが自分の文字 (チャンネルや音量) を重ねたもの。ここから先は文字も絵も同じビームで描く
    const picture = (x: Float) => {
      const at = vec2(x, uv().y);
      const osd = this.osd.sample(at).level(int(0)).toConst();
      // 白い文字は緑に光り、メニューの黒い地は絵を隠す
      return this.frame.sample(at).level(int(0)).rgb.mul(osd.a.oneMinus()).add(vec3(0.28, 1, 0.48).mul(osd.r));
    };
    const signal = Fn(([x]: [Float]) => {
      // 左右の端ほど、赤と青のビームがわずかにずれる
      const side = x.sub(0.5), off = side.mul(side.abs()).mul(0.0022).toConst();
      return pow(vec3(picture(x.add(off)).r, picture(x).g, picture(x.sub(off)).b).max(0), vec3(2.35));
    });
    // 関数は 1 つの値しか返せないので、太さは関数の外の変数に書く
    const moment = property("vec3");
    const energy = Fn(() => {
      // 信号の 1 画素の幅。単位はフィールドの走査線の間隔
      const delta = this.size.y.div(this.size.x).mul(0.5 * (4 / 3)).toConst();
      const x = uv().x.mul(this.size.x).toConst(), radius = float(MAX_SPOT).div(delta).toConst();
      const energy = vec3(0).toVar();
      moment.assign(vec3(0));
      Loop({ start: int(floor(x.sub(radius))), end: int(floor(x.add(radius))), type: "int", condition: "<=" }, ({ i }) => {
        const c = signal(float(i).add(0.5).div(this.size.x)).toConst();
        const d = x.sub(float(i)).mul(delta).toConst();
        const width = sqrt(c).mul(MAX_SPOT - least).add(least).toConst();
        const e = c.mul(between(d.sub(delta), d, width)).toConst();
        energy.addAssign(e);
        moment.addAssign(width.mul(e));
      });
      return energy;
    })().toVar();
    return outputStruct(vec4(energy, 1), vec4(moment.div(energy.max(1e-6)).clamp(least, MAX_SPOT), 1));
  }

  /** `at` での走査線の明るさ */
  scanlines(at: Vec2): Vec3 {
    return Fn(() => {
      // 単位は走査線の間隔 (映像の 2 行)
      const rows = this.size.y.mul(0.5);
      const y = at.y.mul(rows).toConst();
      const tall = length(vec2(dFdx(y), dFdy(y))).clamp(0.02, 1).toConst();
      const reach = tall.mul(0.5).add(MAX_SPOT);
      const first = max(ceil(y.sub(0.5).sub(reach)), 0), last = min(floor(y.sub(0.5).add(reach)), rows.sub(1));
      const sum = vec3(0).toVar();
      // 1 本ずつ、画素の高さぶん積分する
      Loop({ start: int(first), end: int(last), type: "int", condition: "<=" }, ({ i }) => {
        const k = float(i);
        // 2 行の境目を読むと、両方のフィールドの平均になる
        const row = vec2(at.x, k.mul(2).add(1).div(this.size.y)).toConst();
        const width = this.width.sample(row).level(int(0)).rgb.max(0.05).toConst();
        const d = k.add(0.5).sub(y).toConst();
        sum.addAssign(this.energy.sample(row).level(int(0)).rgb.mul(between(d.sub(tall.mul(0.5)), d.add(tall.mul(0.5)), width)));
      });
      // 離れて走査線が画素に近い細さになるところでは、縞が出ないように平均へ戻す
      return mix(sum.div(tall), this.energy.sample(at).level(int(0)).rgb, smoothstep(0.42, 0.68, tall));
    })();
  }

  /** 管面のガラスの中で散る光 */
  glow(at: Vec2): Vec3 {
    return this.glowing.sample(at).level(int(0)).rgb;
  }

  render(renderer: THREE.WebGPURenderer, frame: THREE.DataTexture, osd: THREE.Texture): void {
    const { width, height } = frame.image;
    this.lines.setSize(width!, height!);
    const before = renderer.getRenderTarget();
    const draw = (m: THREE.NodeMaterial, to: THREE.RenderTarget) => {
      this.quad.material = m;
      renderer.setRenderTarget(to);
      this.quad.render(renderer);
    };
    this.frame.value = frame;
    this.osd.value = osd;
    this.size.value.set(width!, height!);
    draw(this.beam, this.lines);
    const [a, b] = this.small;
    draw(this.shrink, a);
    this.from.value = a.texture;
    this.step.value.set(1 / GLOW.w, 0);
    draw(this.blur, b);
    this.from.value = b.texture;
    this.step.value.set(0, 1 / GLOW.h);
    draw(this.blur, a);
    renderer.setRenderTarget(before);
  }
}

/** アパーチャグリル。明るいところほど縞を浅くして、平均の明るさを変えない。`x` は管面の左右の位置 */
export const grille = Fn(([c, x]: [Vec3, Float]) => {
  const TRIADS = 500;
  const t = x.mul(TRIADS).toConst();
  const p = float(1).div(max(length(vec2(dFdx(t), dFdy(t))), 1e-4)).toConst();
  const t1 = smoothstep(2, 3, p).toConst(), t2 = smoothstep(4, 5, p).toConst();
  const c1 = cos(vec3(t.mul(6.283185).sub(1.047198)).sub(vec3(0, 2.094395, 4.18879))).toConst();
  const c2 = c1.mul(c1).mul(2).sub(1);
  const v = c.div(float(0.5).sub(t2.mul(0.125))).toConst();
  const a1 = v.min(1).mul(t1).mul(0.5).min(c.oneMinus().mul(t1)).max(0);
  const a2 = v.mul(t2).mul(0.125).min(vec3(0.5).sub(c)).max(0);
  return c.add(a1.mul(c1)).add(a2.mul(c2));
});
