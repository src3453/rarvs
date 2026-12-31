// 部屋を描いてから画面に出すまで。何を通すかは画質 (`quality.ts`) で決まる。
import * as THREE from "three/webgpu";
import {
  Fn, builtinAOContext, builtinIndirectSpecularContext, context, convertToTexture, float, fract, luminance, mix, mrt, normalView, packNormalToRGB, pass, roughness, rtt, sRGBTransferOETF, sample,
  screenCoordinate, screenUV, sin, smoothstep, textureSize, uniform, unpackRGBToNormal, uv, vec2, vec3, vec4, velocity, velocityViewZ,
} from "three/tsl";
import { bloom } from "three/examples/jsm/tsl/display/BloomNode.js";
import { temporalDenoise } from "three/examples/jsm/tsl/display/DenoiseNode.js";
import { fxaa } from "three/examples/jsm/tsl/display/FXAANode.js";
import { motionBlur } from "three/examples/jsm/tsl/display/MotionBlur.js";
import { reprojectedBeauty } from "three/examples/jsm/tsl/display/ReprojectedBeautyNode.js";
import { ssao } from "three/examples/jsm/tsl/display/SSAONode.js";
import { ssr } from "three/examples/jsm/tsl/display/SSRNode.js";
import { Edge } from "./edge.ts";
import { Eye } from "./eye.ts";
import { Lens } from "./lens.ts";
import { hdrDisplay, running, settings } from "./quality.ts";
import { tonemap } from "./tone.ts";

/** 映り込みを探す距離と、面の後ろを詰まっているとみなす厚み (部屋の長さの単位)。`most` より明るいものは抑え、粒が光らないようにする */
const REFLECT = { reach: 14, thickness: 0.4, most: 2 };
/** 面の粗さがこの範囲を超えると、映り込みをやめて部屋全体の環境光に任せる */
const ROUGH = [0.6, 0.85];
/** 陰りを探す半径 (部屋の長さの単位) と、その強さ */
const SHADE = { radius: 1.2, strength: 2 };
/** シャッターを開けている時間 [秒]。フレームレートが違っても、ぶれの長さが同じになる */
const SHUTTER = 1 / 90;
/** 指したものを光らせる色と、縁の濃さ。面は、いちばん明るいときに元の明るさを `lift` だけ増やし、光を `add` だけ足す */
const LIT = { color: [1, 0.86, 0.58], edge: 0.85, lift: 0.8, add: 0.08 };

const BRIGHTNESS = "revhs-brightness";
/** 画面全体の明るさの幅と刻み [%] */
export const BRIGHTNESS_RANGE = { least: 50, most: 200, step: 5 };
const kept = Number(localStorage.getItem(BRIGHTNESS) ?? 100);
const exposure = uniform(kept >= BRIGHTNESS_RANGE.least && kept <= BRIGHTNESS_RANGE.most ? kept / 100 : 1);

/** 画面全体の明るさ [%]。トーンマッピングの露出として渡す。100 が標準で、変えるとすぐ効く。選んだものはブラウザに残す */
export const brightness = {
  get percent(): number {
    return Math.round(exposure.value * 100);
  },
  set percent(to: number) {
    exposure.value = to / 100;
    if (to === 100) localStorage.removeItem(BRIGHTNESS);
    else localStorage.setItem(BRIGHTNESS, `${to}`);
  },
};

export class Composer {
  private pipeline: THREE.RenderPipeline;
  private eye = new Eye();
  /** ピントを合わせるレンズ。被写界深度を付けないときは `null` */
  readonly lens = settings.dof ? new Lens() : null;
  private scenePass: THREE.PassNode;
  private edge: Edge;
  private time = uniform(0);
  /** 画面に出せるいちばん明るい光。1 が SDR の白 */
  private peak = uniform(1);
  /** 配信モードか。周辺の減光とフィルムの粒を足さず、露出も動かさない */
  private plain = uniform(0);
  /** 1 コマに動いた長さに対する、ぶれの長さ */
  private shutter = uniform(0);

  constructor(private renderer: THREE.WebGPURenderer, scene: THREE.Scene, camera: THREE.PerspectiveCamera) {
    const samples = settings.smoothing === "msaa" ? 4 : 0;
    this.scenePass = pass(scene, camera, { samples });
    const seen = settings.ssr || settings.ssao || settings.blur || this.lens ? this.rich(scene, camera) : this.scenePass.getTextureNode();

    // 慣れた目で見た明るさにしてから、にじませる
    let light = seen.rgb.mul(mix(this.eye.exposure, float(1), this.plain));
    if (settings.bloom) light = light.add(bloom(vec4(light, 1), 0.15, 0.42, 0.95).rgb);
    let shown = vec4(sRGBTransferOETF(tonemap(settings.tone, light, exposure, this.peak)) as THREE.Node<"vec3">, 1);
    if (settings.smoothing === "fxaa") shown = fxaa(shown) as unknown as typeof shown;
    // 光は画面の色に重ねる。部屋の明るさにも、映り込みや露出にも影響しない
    this.edge = new Edge(scene, camera, this.scenePass, samples);
    const warm = vec3(...(LIT.color as [number, number, number]));
    // 面は、明るいところほど控えめに足して (スクリーン合成)、模様や文字を残す
    const gain = shown.rgb.mul(LIT.lift).add(LIT.add).mul(warm).mul(this.edge.glow);
    const glowing = shown.rgb.add(gain.mul(shown.rgb.clamp(0, 1).oneMinus()));
    const lined = mix(glowing, warm, this.edge.strength.mul(LIT.edge));

    // 周辺の減光と、フィルムの粒
    const off = uv().sub(0.5);
    const grain = fract(sin(screenCoordinate.xy.dot(vec2(12.9898, 78.233)).add(this.time)).mul(43758.5453)).sub(0.5).mul(0.014).mul(this.plain.oneMinus());
    this.pipeline = new THREE.RenderPipeline(renderer, vec4(lined.mul(off.dot(off).mul(0.55).mul(this.plain.oneMinus()).oneMinus()).add(grain), 1));
    // 粒は、表示用の色に直したあとに足す
    this.pipeline.outputColorTransform = false;

    // 光の上限は、ウィンドウを HDR の画面と SDR の画面のあいだで動かしたときにも合わせ直す
    if (settings.hdr && running(renderer) === "webgpu") {
      const fit = () => void (this.peak.value = hdrDisplay.matches ? settings.peak : 1);
      hdrDisplay.addEventListener("change", fit);
      fit();
    }
  }

  /** 先に向きと動きだけを描き、それを使って映り込み、陰り、被写界深度、モーションブラーを加える */
  private rich(scene: THREE.Scene, camera: THREE.PerspectiveCamera) {
    const first = pass(scene, camera, { type: THREE.UnsignedByteType });
    first.transparent = false;
    first.setMRT(mrt({ output: packNormalToRGB(normalView), velocity: vec4(velocity, velocityViewZ, roughness) }));
    first.getTexture("velocity").type = THREE.HalfFloatType;
    this.surround(first, camera);
    const sharp = this.scenePass.getTextureNode();
    const drawn = this.lens?.blur(sharp, first.getViewZNode()) ?? sharp;
    if (!settings.blur) return drawn;
    // 動きは画面の端から端までが 2 で、上が正
    return motionBlur(convertToTexture(drawn), first.getTextureNode("velocity").xy.mul(vec2(0.5, -0.5)).mul(this.shutter));
  }

  /** 映り込み (SSR) と陰り (SSAO) を求めて、部屋の環境光に混ぜる。灯りから直接当たる光は変えない */
  private surround(first: THREE.PassNode, camera: THREE.PerspectiveCamera): void {
    const depth = first.getTextureNode("depth"), packed = first.getTextureNode(), moved = first.getTextureNode("velocity");
    const normal: any = sample((at) => unpackRGBToNormal(packed.sample(at)));
    const contexts: any[] = [];
    if (settings.ssr) {
      const rough: any = sample((at) => moved.sample(at).w);
      // 前のコマの絵から探す。粗い面ほど向きを散らして、ぼけた映り込みにする
      const found = ssr(rtt(reprojectedBeauty(this.scenePass, first)) as any, depth, normal, { stochastic: true, roughnessNode: rough, camera });
      found.resolutionScale = settings.ssrScale;
      found.maxDistance.value = REFLECT.reach;
      found.thickness.value = REFLECT.thickness;
      found.maxLuminance.value = REFLECT.most;
      // 散らした粒は、映り込みだけを前のコマと重ねて消す (SVGF)。画面ごと重ねる TRAA では、動きの向きが分からない
      // テレビの映像が尾を引き、走査線もぼける
      const clean = temporalDenoise(this.calm(found.getTextureNode()) as any, {
        depth, normal, camera, velocity: moved as any, roughness: rough, hitDistance: found.getHitDistanceNode(), coverage: true,
      });
      const light = clean.getTextureNode().sample(screenUV);
      const share = light.a.mul(smoothstep(ROUGH[0], ROUGH[1], rough.sample(screenUV)).oneMinus());
      contexts.push(builtinIndirectSpecularContext(vec4(light.rgb.mul(share), share)));
    }
    if (settings.ssao) {
      const shade = ssao(depth, normal, camera);
      shade.resolutionScale = settings.ssaoScale;
      shade.radius.value = SHADE.radius;
      shade.intensity.value = SHADE.strength;
      contexts.push(builtinAOContext(shade.getTextureNode().sample(screenUV).r));
    }
    if (contexts.length) this.scenePass.contextNode = context(Object.assign({}, ...contexts.map((c) => c.value)));
  }

  /** まわりの 8 画素のどれよりも明るい粒を、まわりに揃える。色は、見つかった割合を掛ける前の値に戻す */
  private calm(found: THREE.TextureNode) {
    const steady = Fn(() => {
      const texel = vec2(1).div(vec2(textureSize(found))).toConst();
      const here = found.sample(uv()).toConst();
      const top = float(0).toVar();
      for (const [x, y] of [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [-1, 1], [1, -1], [-1, -1]]) {
        top.assign(top.max(luminance(found.sample(uv().add(texel.mul(vec2(x, y)))).rgb)));
      }
      const keep = top.div(luminance(here.rgb).max(1e-5)).min(1);
      return vec4(here.rgb.mul(keep).div(here.a.max(1e-3)), here.a);
    })();
    return rtt(steady, null, null, { resolutionScale: settings.ssrScale, depthBuffer: false });
  }

  set steady(on: boolean) {
    this.plain.value = +on;
  }

  /** 光らせるものを決める */
  mark(objects: THREE.Object3D[]): void {
    this.edge.mark(objects);
  }

  render(dt: number): void {
    this.time.value = (this.time.value + dt) % 10;
    this.shutter.value = SHUTTER / dt;
    this.edge.update(innerWidth, innerHeight, dt);
    this.pipeline.render();
    // 次のコマの露出を決める
    this.eye.look(this.renderer, this.scenePass.getTexture("output"), dt);
  }
}
