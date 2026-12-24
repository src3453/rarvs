// 目の慣れ (自動露出)。画面の明るさを測り、露出をゆっくり合わせる。
// 測るのも合わせるのも GPU の中で済ませ、画素を読み戻して描画を待たせることはしない。
import * as THREE from "three";
import { FullScreenQuad, Pass } from "three/examples/jsm/postprocessing/Pass.js";

/** 露出を変えない明るさ。夜に灯りをつけた部屋の平均に合わせてある */
const NORMAL = 0.04;
/** 明るさの違いを、どこまで打ち消すか。1 なら昼も夜も同じ明るさになる。暗い側は、夜が暗いまま残るように弱くする */
const ADAPT = { bright: 0.5, dark: 0.22 };
/** 露出の下限と上限 */
const RANGE = [0.6, 1.7];
/** 慣れるまでの時間 [秒]。まぶしさにはすぐ、暗さにはゆっくり慣れる */
const TO_BRIGHT = 0.45, TO_DARK = 2.2;

const vertexShader = "varying vec2 vUv; void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }";

/** 画面を 32×18 に分け、それぞれの明るさの対数をとる。小さな光る点に引っぱられないように、対数で平均する */
const METER = `
  uniform sampler2D tScene; varying vec2 vUv;
  void main() {
    float sum = 0.0;
    for (int y = 0; y < 6; y++) for (int x = 0; x < 6; x++) {
      vec2 at = vUv + (vec2(x, y) - 2.5) / 6.0 / vec2(32.0, 18.0);
      float l = dot(texture2D(tScene, at).rgb, vec3(0.2126, 0.7152, 0.0722));
      sum += l > 0.0005 ? log2(min(l, 16.0)) : log2(0.0005);
    }
    gl_FragColor = vec4(sum / 36.0, 0.0, 0.0, 1.0);
  }`;

/** 見ている真ん中を重く平均し、前の露出 (対数) から少しずつ近づける */
const FOLLOW = `
  uniform sampler2D tMeter, tBefore; uniform float uDt; uniform bool uFirst;
  void main() {
    float sum = 0.0, all = 0.0;
    for (int y = 0; y < 18; y++) for (int x = 0; x < 32; x++) {
      vec2 d = (vec2(x, y) + 0.5) / vec2(32.0, 18.0) - 0.5;
      float w = exp(-4.0 * dot(d, d));
      sum += w * texelFetch(tMeter, ivec2(x, y), 0).r;
      all += w;
    }
    float off = log2(${NORMAL}) - sum / all;
    float want = clamp(off * (off < 0.0 ? ${ADAPT.bright} : ${ADAPT.dark}), log2(${RANGE[0]}), log2(${RANGE[1]}));
    float before = texelFetch(tBefore, ivec2(0), 0).r;
    float time = want < before ? ${TO_BRIGHT} : ${TO_DARK};
    gl_FragColor = vec4(uFirst ? want : mix(before, want, 1.0 - exp(-uDt / time)), 0.0, 0.0, 1.0);
  }`;

const APPLY = `
  uniform sampler2D tScene, tEye; varying vec2 vUv;
  void main() {
    vec4 c = texture2D(tScene, vUv);
    gl_FragColor = vec4(c.rgb * exp2(texelFetch(tEye, ivec2(0), 0).r), c.a);
  }`;

const small = (w: number, h: number) =>
  new THREE.WebGLRenderTarget(w, h, { type: THREE.HalfFloatType, minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter, depthBuffer: false });

function quad(fragmentShader: string, uniforms: Record<string, THREE.IUniform>): { screen: FullScreenQuad; uniforms: Record<string, THREE.IUniform> } {
  const material = new THREE.ShaderMaterial({ vertexShader, fragmentShader, uniforms, depthTest: false, depthWrite: false });
  return { screen: new FullScreenQuad(material), uniforms };
}

/** 部屋を描いたすぐあと、にじみの前に置く。にじみは慣れた目で見た明るさから出る */
export class EyePass extends Pass {
  private meter = small(32, 18);
  /** 今と、1 つ前の露出 (2 を底とする対数) */
  private now = small(1, 1);
  private before = small(1, 1);
  private first = true;
  private measure = quad(METER, { tScene: { value: null } });
  private follow = quad(FOLLOW, { tMeter: { value: this.meter.texture }, tBefore: { value: null }, uDt: { value: 0 }, uFirst: { value: true } });
  private apply = quad(APPLY, { tScene: { value: null }, tEye: { value: null } });

  override render(renderer: THREE.WebGLRenderer, writeBuffer: THREE.WebGLRenderTarget, readBuffer: THREE.WebGLRenderTarget, dt: number): void {
    this.measure.uniforms.tScene.value = readBuffer.texture;
    renderer.setRenderTarget(this.meter);
    this.measure.screen.render(renderer);

    [this.now, this.before] = [this.before, this.now];
    this.follow.uniforms.tBefore.value = this.before.texture;
    this.follow.uniforms.uDt.value = dt;
    this.follow.uniforms.uFirst.value = this.first;
    this.first = false;
    renderer.setRenderTarget(this.now);
    this.follow.screen.render(renderer);

    this.apply.uniforms.tScene.value = readBuffer.texture;
    this.apply.uniforms.tEye.value = this.now.texture;
    renderer.setRenderTarget(this.renderToScreen ? null : writeBuffer);
    this.apply.screen.render(renderer);
  }
}
