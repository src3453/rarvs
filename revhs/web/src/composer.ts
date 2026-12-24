// 部屋を描いてから画面に出すまで。何を通すかは画質 (`quality.ts`) で決まる。
import * as THREE from "three/webgpu";
import {
  builtinIndirectDiffuseContext, convertToTexture, fract, mrt, normalView, packNormalToRGB, pass, renderOutput, rtt, sample, screenCoordinate, screenUV,
  sin, uniform, unpackRGBToNormal, uv, vec2, vec3, vec4, velocity, velocityViewZ,
} from "three/tsl";
import { bloom } from "three/examples/jsm/tsl/display/BloomNode.js";
import { temporalDenoise } from "three/examples/jsm/tsl/display/DenoiseNode.js";
import { fxaa } from "three/examples/jsm/tsl/display/FXAANode.js";
import { motionBlur } from "three/examples/jsm/tsl/display/MotionBlur.js";
import { reprojectedBeauty } from "three/examples/jsm/tsl/display/ReprojectedBeautyNode.js";
import { ssgi } from "three/examples/jsm/tsl/display/SSGINode.js";
import { Eye } from "./eye.ts";
import { Lens } from "./lens.ts";
import { running, settings } from "./quality.ts";

/** 照り返しの強さと、届く範囲 (部屋の長さの単位) */
const GI = { strength: 6, radius: 10 };
/** シャッターを開けている時間 [秒]。フレームレートが違っても、ぶれの長さが同じになる */
const SHUTTER = 1 / 90;

export class Composer {
  private pipeline: THREE.RenderPipeline;
  private eye = new Eye();
  /** ピントを合わせるレンズ。被写界深度を付けないときは `null` */
  readonly lens = settings.dof ? new Lens() : null;
  private scenePass: THREE.PassNode;
  private time = uniform(0);
  /** 1 コマに動いた長さに対する、ぶれの長さ */
  private shutter = uniform(0);

  constructor(private renderer: THREE.WebGPURenderer, scene: THREE.Scene, camera: THREE.PerspectiveCamera) {
    // WebGL 2 では照り返しの計算が粒だらけになるので、使わない
    const bounce = settings.bounce && running(renderer) === "webgpu" && renderer.hasFeature("rg11b10ufloat-renderable");
    this.scenePass = pass(scene, camera, { samples: settings.smoothing === "msaa" ? 4 : 0 });
    const seen = bounce || settings.blur || this.lens ? this.rich(scene, camera, bounce) : this.scenePass.getTextureNode();

    // 慣れた目で見た明るさにしてから、にじませる
    let light = seen.rgb.mul(this.eye.exposure);
    if (settings.bloom) light = light.add(bloom(vec4(light, 1), 0.15, 0.42, 0.95).rgb);
    let shown = renderOutput(vec4(light, 1));
    if (settings.smoothing === "fxaa") shown = fxaa(shown) as unknown as typeof shown;

    // 周辺の減光と、フィルムの粒
    const off = uv().sub(0.5);
    const grain = fract(sin(screenCoordinate.xy.dot(vec2(12.9898, 78.233)).add(this.time)).mul(43758.5453)).sub(0.5).mul(0.014);
    this.pipeline = new THREE.RenderPipeline(renderer, vec4(shown.rgb.mul(off.dot(off).mul(0.55).oneMinus()).add(grain), 1));
    // 粒は、表示用の色に直したあとに足す
    this.pipeline.outputColorTransform = false;
  }

  /** 先に向きと動きだけを描き、それを使って照り返し、被写界深度、モーションブラーを加える */
  private rich(scene: THREE.Scene, camera: THREE.PerspectiveCamera, bounce: boolean) {
    const first = pass(scene, camera, { type: THREE.UnsignedByteType });
    first.transparent = false;
    first.setMRT(mrt({ output: packNormalToRGB(normalView), velocity: vec3(velocity, velocityViewZ) }));
    first.getTexture("velocity").type = THREE.HalfFloatType;
    if (bounce) this.bounce(first, camera);
    const sharp = this.scenePass.getTextureNode();
    const drawn = this.lens?.blur(sharp, first.getViewZNode()) ?? sharp;
    if (!settings.blur) return drawn;
    // 動きは画面の端から端までが 2 で、上が正
    return motionBlur(convertToTexture(drawn), first.getTextureNode("velocity").xy.mul(vec2(0.5, -0.5)).mul(this.shutter));
  }

  /** 前のコマの明るさから照り返しを求めて、部屋の間接光として使う */
  private bounce(first: THREE.PassNode, camera: THREE.PerspectiveCamera): void {
    const depth = first.getTextureNode("depth"), packed = first.getTextureNode();
    const normal: any = sample((at) => unpackRGBToNormal(packed.sample(at)));
    const gi = ssgi(rtt(reprojectedBeauty(this.scenePass, first)), depth, normal, camera);
    gi.stepCount.value = 8;
    gi.radius.value = GI.radius;
    gi.giIntensity.value = GI.strength;
    // 粗い粒は、照り返しだけを前のコマと重ねて消す (SVGF)。画面ごと重ねる TRAA では、動きの向きが分からない
    // テレビの映像が尾を引き、走査線もぼける
    const clean = temporalDenoise(vec4(gi.getGINode().rgb, gi.getAONode().r), { depth, normal, camera, velocity: first.getTextureNode("velocity"), alpha: true });
    const light = clean.getTextureNode().sample(screenUV);
    this.scenePass.contextNode = builtinIndirectDiffuseContext(vec4(light.rgb.mul(Math.PI), light.a.oneMinus()));
  }

  render(dt: number): void {
    this.time.value = (this.time.value + dt) % 10;
    this.shutter.value = SHUTTER / dt;
    this.pipeline.render();
    // 次のコマの露出を決める
    this.eye.look(this.renderer, this.scenePass.getTexture("output"), dt);
  }
}
