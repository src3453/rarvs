// 管面に当たる電子ビームの計算。Andrew Duffey 氏の crt-beans (MIT) の slang シェーダーを、WebGL 2 と three.js に移したもの。
//   https://github.com/libretro/slang-shaders/tree/master/crt/shaders/crt-beans
//   著作権表示とライセンス文は THIRD_PARTY_NOTICES.md にある。
//
// 元との違い:
// - 横の走査の結果 (明るさと太さ) を整数に詰めず、2 枚のテクスチャに分ける。テレビに寄っても横の補間が効く
// - 縦の積分とグリルは、平らな画面ではなく部屋に置いた管面の上で、画素ごとの細かさを測って計算する
// - 2 つのフィールドを同じ位置の走査線に重ねる。交互にずらすと、目の中で平均されて走査線が見えなくなる
import * as THREE from "three";
import { FullScreenQuad } from "three/examples/jsm/postprocessing/Pass.js";

/** ビームの太さの上限 (走査線の間隔が 1) と、上限に対する下限の割合 */
const MAX_SPOT = 0.7;
const MIN_SPOT = 0.5;
/** にじみを計算する細かさと、広がり (画面の高さに対する割合) */
const GLOW = { w: 128, h: 96, sigma: 0.05 };

const f = (v: number) => v.toFixed(6);

const QUAD = `
out vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}`;

// k(u) = 1 - 3u² + 2|u|³ の不定積分。k は -1..1 で 1 になる山
const PRIMITIVE = `
vec3 primitive(vec3 u) { return u * (1.0 + u * u * (0.5 * abs(u) - 1.0)); }`;

/** 横の走査: 明るいほど太いビームを、走査線に沿って重ねる */
const BEAM = `
precision highp float;
uniform sampler2D tFrame, tOsd;
uniform vec2 uSize;
in vec2 vUv;
layout(location = 0) out vec4 oEnergy;
layout(location = 1) out vec4 oWidth;
const float MIN_WIDTH = ${f(MAX_SPOT * MIN_SPOT)}, MAX_WIDTH = ${f(MAX_SPOT)};
${PRIMITIVE}

// 届いた映像に、テレビが自分の文字 (チャンネルや音量) を重ねたもの。ここから先は文字も絵も同じビームで描く
vec3 picture(float x) {
  vec2 at = vec2(x, vUv.y);
  vec4 osd = textureLod(tOsd, at, 0.0);
  // 白い文字は緑に光り、メニューの黒い地は絵を隠す
  return textureLod(tFrame, at, 0.0).rgb * (1.0 - osd.a) + vec3(0.28, 1.0, 0.48) * osd.r;
}

vec3 signal(float x) {
  // 左右の端ほど、赤と青のビームがわずかにずれる
  float side = x - 0.5, off = side * abs(side) * 0.0022;
  vec3 c = vec3(picture(x + off).r, picture(x).g, picture(x - off).b);
  return pow(max(c, 0.0), vec3(2.35));
}

void main() {
  // 信号の 1 画素の幅。単位はフィールドの走査線の間隔
  float delta = 0.5 * (4.0 / 3.0) * uSize.y / uSize.x;
  float x = vUv.x * uSize.x, radius = MAX_WIDTH / delta;
  vec3 energy = vec3(0.0), moment = vec3(0.0);
  for (int i = int(floor(x - radius)); i <= int(floor(x + radius)); i++) {
    vec3 c = signal((float(i) + 0.5) / uSize.x);
    float d = (x - float(i)) * delta;
    vec3 width = MIN_WIDTH + sqrt(c) * (MAX_WIDTH - MIN_WIDTH);
    vec3 e = c * (primitive(clamp(d / width, -1.0, 1.0)) - primitive(clamp((d - delta) / width, -1.0, 1.0)));
    energy += e;
    moment += width * e;
  }
  oEnergy = vec4(energy, 1.0);
  oWidth = vec4(clamp(moment / max(energy, 1e-6), MIN_WIDTH, MAX_WIDTH), 1.0);
}`;

/** にじみの下ごしらえ: 小さくする */
const SHRINK = `
precision highp float;
uniform sampler2D tFrom;
in vec2 vUv;
out vec4 oColor;
void main() {
  vec3 c = vec3(0.0);
  for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++)
    c += texture(tFrom, vUv + vec2(i, j) / vec2(${f(GLOW.w * 3)}, ${f(GLOW.h * 3)})).rgb;
  oColor = vec4(c / 9.0, 1.0);
}`;

/** ガウスぼかし。2 画素を 1 回の補間で読む */
const BLUR = `
precision highp float;
uniform sampler2D tFrom;
uniform vec2 uStep;
in vec2 vUv;
out vec4 oColor;
void main() {
  const float s = ${f(GLOW.sigma * GLOW.h)};
  vec3 c = texture(tFrom, vUv).rgb;
  float sum = 1.0;
  for (float i = 1.0; i < s * 3.0; i += 2.0) {
    float a = exp(-i * i / (2.0 * s * s)), b = exp(-(i + 1.0) * (i + 1.0) / (2.0 * s * s)), w = a + b;
    vec2 at = uStep * (i + b / w);
    c += (texture(tFrom, vUv + at).rgb + texture(tFrom, vUv - at).rgb) * w;
    sum += 2.0 * w;
  }
  oColor = vec4(c / sum, 1.0);
}`;

/** 管面のシェーダーに入れる関数。`tEnergy` `tWidth` `tGlow` `uSize` を使う */
export const TUBE = `
uniform sampler2D tEnergy, tWidth, tGlow;
uniform vec2 uSize;
${PRIMITIVE}

vec3 scanlines(vec2 uv) {
  // 単位は走査線の間隔 (映像の 2 行)
  float y = (1.0 - uv.y) * uSize.y * 0.5;
  float tall = clamp(length(vec2(dFdx(y), dFdy(y))), 0.02, 1.0);
  float reach = ${f(MAX_SPOT)} + 0.5 * tall;
  float first = max(ceil(y - 0.5 - reach), 0.0), last = min(floor(y - 0.5 + reach), uSize.y * 0.5 - 1.0);
  vec3 sum = vec3(0.0);
  // 1 本ずつ、画素の高さぶん積分する
  for (float k = first; k <= last; k++) {
    // 2 行の境目を読むと、両方のフィールドの平均になる
    vec2 at = vec2(uv.x, 1.0 - (2.0 * k + 1.0) / uSize.y);
    vec3 width = max(textureLod(tWidth, at, 0.0).rgb, 0.05);
    float d = k + 0.5 - y;
    sum += textureLod(tEnergy, at, 0.0).rgb
      * (primitive(clamp((d + 0.5 * tall) / width, -1.0, 1.0)) - primitive(clamp((d - 0.5 * tall) / width, -1.0, 1.0)));
  }
  // 離れて走査線が画素に近い細さになるところでは、縞が出ないように平均へ戻す
  return mix(sum / tall, textureLod(tEnergy, uv, 0.0).rgb, smoothstep(0.42, 0.68, tall));
}

// アパーチャグリル。明るいところほど縞を浅くして、平均の明るさを変えない
vec3 grille(vec3 c, float x) {
  const float TRIADS = 500.0;
  float t = x * TRIADS;
  float p = 1.0 / max(length(vec2(dFdx(t), dFdy(t))), 1e-4);
  float t1 = smoothstep(2.0, 3.0, p), t2 = smoothstep(4.0, 5.0, p);
  float phase = 6.283185 * t - 1.047198;
  vec3 c1 = cos(phase - vec3(0.0, 2.094395, 4.188790));
  vec3 c2 = 2.0 * c1 * c1 - 1.0;
  vec3 v = c / (0.5 - 0.125 * t2);
  vec3 a1 = max(min(0.5 * t1 * min(v, 1.0), t1 * (1.0 - c)), 0.0);
  vec3 a2 = max(min(0.125 * t2 * v, 0.5 - c), 0.0);
  return c + a1 * c1 + a2 * c2;
}`;

/** 映像が届くか、テレビの文字が変わるたびに、管面のシェーダーが読むテクスチャを作る */
export class Beam {
  private lines = new THREE.WebGLRenderTarget(1, 1, {
    count: 2, type: THREE.HalfFloatType, minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter, depthBuffer: false,
  });
  private small = [0, 1].map(() => new THREE.WebGLRenderTarget(GLOW.w, GLOW.h, { type: THREE.HalfFloatType, depthBuffer: false }));
  private quad = new FullScreenQuad();
  private beam = pass(BEAM, { tFrame: { value: null }, tOsd: { value: null }, uSize: { value: new THREE.Vector2() } });
  private shrink = pass(SHRINK, { tFrom: { value: null } });
  private blur = pass(BLUR, { tFrom: { value: null }, uStep: { value: new THREE.Vector2() } });

  get energy(): THREE.Texture {
    return this.lines.textures[0];
  }

  get width(): THREE.Texture {
    return this.lines.textures[1];
  }

  get glow(): THREE.Texture {
    return this.small[0].texture;
  }

  render(renderer: THREE.WebGLRenderer, frame: THREE.DataTexture, osd: THREE.Texture): void {
    const { width, height } = frame.image;
    this.lines.setSize(width, height);
    const before = renderer.getRenderTarget();
    const draw = (m: THREE.ShaderMaterial, to: THREE.WebGLRenderTarget) => {
      this.quad.material = m;
      renderer.setRenderTarget(to);
      this.quad.render(renderer);
    };
    this.beam.uniforms.tFrame.value = frame;
    this.beam.uniforms.tOsd.value = osd;
    this.beam.uniforms.uSize.value.set(width, height);
    draw(this.beam, this.lines);
    const [a, b] = this.small;
    this.shrink.uniforms.tFrom.value = this.energy;
    draw(this.shrink, a);
    this.blur.uniforms.tFrom.value = a.texture;
    this.blur.uniforms.uStep.value.set(1 / GLOW.w, 0);
    draw(this.blur, b);
    this.blur.uniforms.tFrom.value = b.texture;
    this.blur.uniforms.uStep.value.set(0, 1 / GLOW.h);
    draw(this.blur, a);
    renderer.setRenderTarget(before);
  }
}

function pass(fragmentShader: string, uniforms: Record<string, THREE.IUniform>): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({ uniforms, vertexShader: QUAD, fragmentShader, glslVersion: THREE.GLSL3, depthTest: false, depthWrite: false });
}
