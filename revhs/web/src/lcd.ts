// 液晶パネル。インターレースの映像を順次走査に直してパネルの画素に合わせ、画素の応答の遅れ、RGB の並び、バックライトを加える。
// RGB の並びは、Gigaherz 氏の lcd3x (パブリックドメイン) の slang シェーダーを、three.js のシェーダー (TSL) に移したもの。
//   https://github.com/libretro/slang-shaders/blob/master/handheld/shaders/lcd3x.slang
//
// 元との違い:
// - 縞の平均の明るさを 1 にそろえ、画面が暗くならないようにした
// - 画素の細かさを測り、縞が潰れる大きさでは消して、モアレを出さない
import * as THREE from "three/webgpu";
import { Fn, dFdx, dFdy, dot, exp, float, floor, int, length, max, min, mix, normalView, positionViewDirection, pow, sin, smoothstep, step, texture, uniform, uv, vec2, vec3, vec4 } from "three/tsl";
import type { TvState } from "./link.ts";
import { settings } from "./quality.ts";
import { FAINT } from "./tone.ts";
import type { Face } from "./tv.ts";

type Vec2 = THREE.Node<"vec2">;
type Vec3 = THREE.Node<"vec3">;

/** 画素が目標の明るさに近づく速さ (時定数 [秒])。暗い色へ変わるときほど遅い */
const RESPONSE = { dark: 0.016, light: 0.008 };
/** 白を映したときに出す光 */
const LIGHT = 1.5;
/**
 * 黒を映しているときに漏れるバックライトの光。白に対する割合。
 * コントラスト比 900:1 のパネルの黒 (1.5 / 900 = 0.0017) が、トーンマッピングで沈んだあとにその明るさで見えるように、方式ごとに変える
 */
const LEAK = FAINT[settings.tone] / LIGHT;
/** 上下の縁の冷陰極管に近いところで、漏れる光が増える割合 */
const BLEED = 0.35;
/** 白の色。冷陰極管のバックライトは、少し青い */
const WHITE = [0.95, 1, 1.07] as const;
/** lcd3x の `brighten_lcd` と `brighten_scanlines`。大きいほど縞が薄い */
const STRIPE = 1.6, ROW = 6;

const luma = (c: Vec3) => dot(c, vec3(0.299, 0.587, 0.114));
const target = (w: number, h: number) =>
  new THREE.RenderTarget(w, h, { type: THREE.HalfFloatType, minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter, depthBuffer: false });

/** 絵の座標は、どれも左上が (0, 0) */
export class Panel implements Face {
  readonly material = new THREE.NodeMaterial();
  readonly gloss = 0.55;
  readonly leak = LEAK;
  private whole = target(1, 1);
  /** いまの画素の明るさと、前のコマの明るさ */
  private cells: THREE.RenderTarget[];
  private quad = new THREE.QuadMesh(new THREE.NodeMaterial());
  private weave = new THREE.NodeMaterial();
  private drive = new THREE.NodeMaterial();
  private frame = texture(new THREE.Texture());
  private osd = texture(new THREE.Texture());
  private picture = texture(this.whole.texture);
  private before = texture(new THREE.Texture());
  private shown = texture(new THREE.Texture());
  private size = uniform(new THREE.Vector2(1, 1));
  private grow = uniform(1);
  /** 映像を映す範囲。パネルの縦横に対する割合で、1 を超えると端が切れる */
  private fit = uniform(new THREE.Vector2(1, 1));
  private passed = uniform(0);
  private light = uniform(0);
  private bright = 1;
  /** 電源を入れてからの時間 [秒]。切れていれば 0 */
  private lit = 0;

  /** パネルの画素の数。届く映像 (754×480) より細かい */
  constructor(private w: number, private h: number) {
    this.cells = [target(w, h), target(w, h)];
    this.before.value = this.cells[1].texture;
    this.shown.value = this.cells[0].texture;
    this.weave.fragmentNode = this.deinterlace();
    this.drive.fragmentNode = this.respond();
    this.material.outputNode = this.look();
  }

  /** 2 つのフィールドを織り込んだ映像のうち、動いて櫛の形にずれたところだけを、上下の行とならす */
  private deinterlace() {
    return Fn(() => {
      const row = vec2(0, float(1).div(this.size.y)).toConst();
      const c = this.frame.sample(uv()).level(int(0)).rgb.toConst();
      const up = this.frame.sample(uv().sub(row)).level(int(0)).rgb.toConst(), down = this.frame.sample(uv().add(row)).level(int(0)).rgb.toConst();
      const comb = luma(c.sub(up)).mul(luma(c.sub(down)));
      return vec4(mix(c, up.add(down).mul(0.25).add(c.mul(0.5)), smoothstep(0.0008, 0.006, comb)), 1);
    })();
  }

  /** Catmull-Rom の補間で映像を広げる。隣り合う 2 画素を 1 回で読み、9 回で済ませる */
  private scale(at: Vec2): Vec3 {
    const p = at.mul(this.size).toConst(), mid = floor(p.sub(0.5)).add(0.5).toConst(), f = p.sub(mid).toConst();
    const w0 = f.mul(f.mul(f.mul(-0.5).add(1)).sub(0.5)).toConst();
    const w1 = f.mul(f).mul(f.mul(1.5).sub(2.5)).add(1).toConst();
    const w3 = f.mul(f).mul(f.mul(0.5).sub(0.5)).toConst();
    const w2 = float(1).sub(w0).sub(w1).sub(w3).toConst(), w12 = w1.add(w2).toConst();
    const xs = [mid.sub(1), mid.add(w2.div(w12)), mid.add(2)].map((v) => v.div(this.size).toConst()), ws = [w0, w12, w3];
    let sum: Vec3 = vec3(0);
    for (let j = 0; j < 3; j++) for (let i = 0; i < 3; i++) sum = sum.add(this.picture.sample(vec2(xs[i].x, xs[j].y)).level(int(0)).rgb.mul(ws[i].x.mul(ws[j].y)));
    return sum.clamp(0, 1);
  }

  /** 画素ごとの目標の明るさを求めて、前の明るさから近づける */
  private respond() {
    return Fn(() => {
      const p = uv().sub(0.5).div(this.fit).toConst(), q = p.mul(this.grow).toConst();
      // オーバースキャンで広げた絵も、映す範囲からははみ出さない
      const reach = max(max(p.x.abs(), p.y.abs()), max(q.x.abs(), q.y.abs()));
      const inside = step(reach, 0.5);
      const c = this.scale(q.add(0.5)).mul(inside).toVar();
      // テレビの文字は、映像の広さとは関係なくパネルに直接描く
      const osd = this.osd.sample(uv()).level(int(0)).toConst();
      c.assign(c.mul(osd.a.oneMinus()).add(vec3(0.28, 1, 0.48).mul(osd.r)).clamp(0, 1));
      const want = pow(c, vec3(2.2)).toConst();
      const slow = mix(vec3(RESPONSE.dark), vec3(RESPONSE.light), want.sqrt());
      return vec4(mix(this.before.sample(uv()).level(int(0)).rgb, want, exp(vec3(this.passed).div(slow).negate()).oneMinus()), 1);
    })();
  }

  private look() {
    return Fn(() => {
      const at = vec2(uv().x, uv().y.oneMinus()).toConst();
      const grid = at.mul(vec2(this.w, this.h)).toConst();
      // 画面の 1 画素に、パネルの画素がいくつ入るか
      const foot = vec2(length(vec2(dFdx(grid.x), dFdy(grid.x))), length(vec2(dFdx(grid.y), dFdy(grid.y)))).max(1e-3).toConst();
      // 寄ったときは画素の角を立て、離れたときは 4 点の平均でちらつきを抑える
      const near = floor(grid.add(0.5)).toConst();
      const sharp = near.add(grid.sub(near).div(foot).clamp(-0.5, 0.5)).toConst();
      const wide = foot.sub(1).max(0).mul(0.3).toConst();
      let sum: Vec3 = vec3(0);
      for (const [x, y] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) sum = sum.add(this.shown.sample(sharp.add(wide.mul(vec2(x, y))).div(vec2(this.w, this.h))).level(int(0)).rgb);
      const c = sum.div(4).toVar();
      // カラーフィルターは管面の蛍光体より色が薄い
      c.assign(mix(c, vec3(luma(c)), 0.05));

      // lcd3x: 赤、緑、青を 1/3 画素ずつずらした縞と、行の境目
      const angle = grid.mul(Math.PI * 2).toConst();
      const seen = smoothstep(0.3, 0.5, max(foot.x, foot.y)).oneMinus().toConst();
      const stripes = sin(vec3(angle.x).add(vec3(1 / 2, 1 / 2 - 2 / 3, 1 / 2 - 4 / 3).mul(Math.PI))).div(STRIPE);
      const rows = sin(angle.y.sub(Math.PI / 2)).div(ROW);
      c.mulAssign(stripes.mul(seen).add(1).mul(rows.mul(seen).add(1)));

      // 斜めから見ると、白が沈んで黒が浮く
      const facing = normalView.dot(positionViewDirection).clamp(0, 1).toConst();
      const p = uv().sub(0.5).toConst();
      const bleed = exp(p.y.abs().sub(0.5).mul(16)).mul(BLEED).add(1);
      const leak = float(LEAK).mul(bleed).mul(facing.oneMinus().mul(2.5).add(1));
      c.assign(c.mul(mix(float(0.62), float(1), facing)).add(leak));
      // バックライトは隅がわずかに暗い
      c.mulAssign(vec3(...WHITE).mul(this.light).mul(p.dot(p).mul(0.3).oneMinus()));
      // 枠のきわに落ちる影
      const edge = min(min(uv().x, uv().x.oneMinus()).mul(this.w / this.h), min(uv().y, uv().y.oneMinus()));
      return vec4(c.mul(LIGHT).add(vec3(0.0022, 0.0023, 0.0026)).mul(smoothstep(-0.002, 0.004, edge)), 1);
    })();
  }

  set(s: TvState): void {
    // 明るさのつまみはバックライトに効く。12 目盛りで 2 倍
    this.bright = 2 ** ((s.brightness - 15) / 12);
    this.grow.value = 1 - s.overscan / 100;
    const wide = this.w / this.h / (4 / 3);
    this.fit.value.set(s.fit === "normal" ? 1 / wide : 1, s.fit === "zoom" ? wide : 1);
  }

  update(dt: number, on: boolean): number {
    this.lit = on ? this.lit + dt : 0;
    // 冷陰極管は、点くまでに少し間があり、点いてからもしばらく明るくなり続ける
    const t = this.lit - 0.9;
    this.light.value = t > 0 ? this.bright * (1 - 0.35 * Math.exp(-t / 0.12) - 0.65 * 0.35 * Math.exp(-t / 9)) * Math.min(1, t / 0.05) : 0;
    return this.light.value;
  }

  render(renderer: THREE.WebGPURenderer, frame: THREE.DataTexture, osd: THREE.Texture, fresh: boolean, dt: number): void {
    if (!this.lit) return;
    const was = renderer.getRenderTarget();
    const draw = (m: THREE.NodeMaterial, to: THREE.RenderTarget) => {
      this.quad.material = m;
      renderer.setRenderTarget(to);
      this.quad.render(renderer);
    };
    if (fresh) {
      const { width, height } = frame.image;
      this.whole.setSize(width!, height!);
      this.size.value.set(width!, height!);
      this.frame.value = frame;
      this.osd.value = osd;
      draw(this.weave, this.whole);
    }
    this.cells.reverse();
    const [now, before] = this.cells;
    this.passed.value = dt;
    this.before.value = before.texture;
    draw(this.drive, now);
    this.shown.value = now.texture;
    renderer.setRenderTarget(was);
  }
}
