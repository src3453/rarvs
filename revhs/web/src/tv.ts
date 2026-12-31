// テレビ。絵はデッキ本体が受像機の復調まで済ませて送ってくるので、ここでは画面だけを受け持つ。
// 液晶パネルは `lcd.ts` にあり、ブラウン管の管面はここにある: 電子ビームの走査線、アパーチャグリル、管面の丸み、電源を入れてから温まるまでと、切ったときに縮む光。
import * as THREE from "three/webgpu";
import { Fn, exp, float, length, max, min, mix, normalView, positionViewDirection, pow, smoothstep, step, uniform, uv, vec2, vec3, vec4 } from "three/tsl";
import { Beam, grille } from "./crt.ts";
import { Panel } from "./lcd.ts";
import type { Frame, Link, TvButton, TvKind, TvState } from "./link.ts";
import { type Model, models } from "./model.ts";
import { type Touch, touchable } from "./touch.ts";
import { canvas, type Grain, OSD } from "./textures.ts";
import { say } from "./words.ts";

/** 画面。ブラウン管の管面か、液晶のパネル */
export interface Face {
  readonly material: THREE.Material;
  /** 前面の映り込みの粗さ */
  readonly gloss: number;
  /** 黒を映していても出る光。白に対する割合 */
  readonly leak: number;
  set(s: TvState): void;
  /** 電源を入れてからの様子を進めて、画面の明るさを返す。`load` は絵の平均の明るさ */
  update(dt: number, on: boolean, load: number): number;
  /** 部屋を描く前に、届いた映像とテレビの文字を画面の光に直す。`fresh` は、どちらかが変わったか */
  render(renderer: THREE.WebGPURenderer, frame: THREE.DataTexture, osd: THREE.Texture, fresh: boolean, dt: number): void;
}

/** テレビごとの、モデルの名前、画面の中心 (モデルの座標)、樹脂のしぼの深さ */
const SETS = {
  crt: { model: "tv", centre: [0, 2.6, 1.9], grain: 2.5, face: () => new Tube() },
  lcd: { model: "lcd", centre: [0, 3.0, 1.3], grain: 0.7, face: () => new Panel(1024, 768) },
  wide: { model: "lcd_wide", centre: [0, 2.906, 1.3], grain: 0.7, face: () => new Panel(1280, 720) },
} as const satisfies Record<TvKind, { model: string; centre: [number, number, number]; grain: number; face: () => Face }>;

/** 管面を動かす値 */
const controls = () => ({ grow: uniform(1), bright: uniform(1), warm: uniform(0), shrink: uniform(1), spot: uniform(0), load: uniform(0) });

/** 管面。光をそのまま出し、部屋の灯りには照らされない */
function tube(beam: Beam, u: ReturnType<typeof controls>): THREE.NodeMaterial {
  const material = new THREE.NodeMaterial();
  material.outputNode = Fn(() => {
    const p = uv().sub(0.5).mul(2).toConst();
    // 明るい絵では高圧が下がり、画面が少し膨らむ
    const grow = u.grow.sub(u.load.mul(0.012)).add(u.warm.oneMinus().mul(0.1));
    const q = p.mul(grow).div(vec2(max(mix(float(1), u.shrink.mul(8), step(u.shrink, 0.12)), 0.004), max(u.shrink, 0.002))).toConst();
    const inside = step(q.x.abs(), 1).mul(step(q.y.abs(), 1));
    // 絵の座標は上から下へ
    const at = vec2(q.x, q.y.negate()).mul(0.5).add(0.5).toConst();

    const c = grille(beam.scanlines(at), uv().x).toVar();
    c.assign(mix(c, beam.glow(at), 0.06).mul(0.93));
    c.mulAssign(inside.mul(u.bright).mul(u.warm).mul(u.warm).mul(u.shrink.oneMinus().mul(2.2).add(1)));
    // 電源を切ったあとに中央に残る光
    const near = p.mul(vec2(4, 3)).toConst();
    c.addAssign(vec3(0.72, 0.86, 1).mul(u.spot).mul(exp(near.dot(near).mul(-26)).mul(5).add(exp(p.dot(p).mul(-9)).mul(0.12))));

    // 消えた管面は真っ黒ではなく、暗い灰緑に見える
    // 真正面を向いた所では丸め誤差で内積が 1 を超え、負の数の `pow` が NaN になる。ぼかしで広がって黒い丸に見えるので、1 で抑える
    const rim = pow(normalView.dot(positionViewDirection).clamp(0, 1).oneMinus(), 3);
    c.assign(c.mul(1.55).add(vec3(0.0042, 0.005, 0.0048)).add(rim.mul(0.01)));
    // 角の丸い枠までの距離
    const round = 0.24;
    const e = p.mul(vec2(4 / 3, 1)).abs().sub(vec2(4 / 3, 1)).add(round).toConst();
    const a = length(e.max(0)).add(min(max(e.x, e.y), 0)).sub(round).toConst();
    c.mulAssign(smoothstep(-0.01, 0.004, a).oneMinus().mul(smoothstep(-0.22, 0, a).oneMinus().mul(0.2).add(0.8)));
    return vec4(c, 1);
  })();
  return material;
}

/** ブラウン管の管面 */
class Tube implements Face {
  readonly gloss = 0.3;
  readonly leak = 0;
  private controls = controls();
  private beam = new Beam();
  readonly material = tube(this.beam, this.controls);

  set(s: TvState): void {
    // 12 目盛りで 2 倍。真ん中 (15) が標準
    this.controls.bright.value = 2 ** ((s.brightness - 15) / 12);
    // 絵を広げるほど、端が枠に隠れる
    this.controls.grow.value = 1 - s.overscan / 100;
  }

  update(dt: number, on: boolean, load: number): number {
    const u = this.controls;
    if (on) {
      // ヒーターが温まるにつれて、ゆっくり明るくなる
      u.shrink.value = 1;
      u.spot.value = 0;
      u.warm.value += (1 - u.warm.value) * (1 - Math.exp(-dt / (u.warm.value < 0.03 ? 6 : 0.55)));
      if (u.warm.value < 0.03) u.warm.value = Math.min(0.031, u.warm.value + dt * 0.04);
    } else if (u.warm.value > 0) {
      u.shrink.value *= Math.exp(-dt / 0.028);
      if (u.shrink.value < 0.004) {
        u.spot.value = u.warm.value;
        u.warm.value = 0;
      }
    } else {
      u.shrink.value = 1;
      u.spot.value *= Math.exp(-dt / 0.32);
    }
    u.load.value += (load - u.load.value) * (1 - Math.exp(-dt / 0.12));
    return on ? u.warm.value ** 2 * u.bright.value : 0;
  }

  render(renderer: THREE.WebGPURenderer, frame: THREE.DataTexture, osd: THREE.Texture, fresh: boolean): void {
    if (fresh) this.beam.render(renderer, frame, osd);
  }
}

/**
 * 1 行を、左上を `x`、`y` に合わせて描く。書体は RARVS のドットフォントで、日本語は半角カナだけ。
 * `size` は 1 字の高さで、うち上の 7/8 がベースラインより上。幅は字ごとに違う
 */
function print(g: CanvasRenderingContext2D, text: string, x: number, y: number, size: number, align: CanvasTextAlign = "left"): void {
  g.font = `${size}px ${OSD}`;
  g.textAlign = align;
  g.fillText(text, x, y + (size * 7) / 8);
}

/** テレビのメニュー。1 行目が題、2 行目が走査の広さ、あれば続く行が Y/C 分離と画面の映し方。選んでいる行は `>` で始まる */
function drawMenu(g: CanvasRenderingContext2D, title: string, rows: string[], scan: number): void {
  const more = 44 * (rows.length - 1);
  // 後ろの絵や、デッキのメニューと重なっても読めるように、地を黒くする
  g.fillStyle = "#000";
  g.fillRect(56, 120, 528, 240 + more);
  g.fillStyle = "#fff";
  const put = (text: string, y: number) => print(g, text, 80, y, 32);
  put(title, 140);
  // `>` と空白は幅が違うので、印と名前を別に描いて左端をそろえる
  rows.forEach((row, i) => {
    const y = i ? 232 + i * 44 : 192;
    if (row[0] === ">") put(">", y);
    print(g, row.slice(1), 104, y, 32);
  });
  // 目盛り: 真ん中が 0、左がアンダースキャン、右がオーバースキャン
  for (let i = -12; i <= 12; i++) {
    const tall = i === scan ? 28 : i === 0 ? 16 : 6;
    g.fillRect(320 + i * 16 - 2, 248 - tall / 2, i === scan ? 8 : 4, tall);
  }
  put(say("< >:ﾁｮｳｾｲ OK:ﾋｮｳｼﾞｭﾝ", "< >:ADJUST OK:RESET"), 284 + more);
  put(say("BACK:ｵﾜﾘ", "BACK:EXIT"), 320 + more);
}

function drawOsd(g: CanvasRenderingContext2D, w: number, h: number, text: string, scan: number): void {
  g.clearRect(0, 0, w, h);
  const [title, ...rows] = text.split("\n");
  if (rows.length) {
    // メニューは 4:3 の幅で作ってあるので、横長の画面では真ん中に置く
    g.save();
    g.translate((w - 640) / 2, 0);
    drawMenu(g, title, rows, scan);
    return g.restore();
  }
  g.fillStyle = "#fff";
  print(g, text, w - 44, 40, text.length <= 2 ? 64 : 32, "right");
  const level = /^(?:VOL|BRIGHT|ｵﾝﾘｮｳ|ｱｶﾙｻ)\s+(\d+)$/.exec(text);
  if (level) for (let i = 0; i < 30; i++) g.fillRect(w - 44 - (30 - i) * 7, 84, i < +level[1] ? 4 : 1, 16);
}

/** 押し続けると繰り返すボタンと、繰り返し始めるまでと間隔 [秒] */
const REPEATS = new Set<TvButton>(["vol_up", "vol_down", "bright_up", "bright_down"]);
const REPEAT_AFTER = 0.45, REPEAT_EVERY = 0.09;

export class Television {
  readonly group: THREE.Group;
  /** 画面から部屋に出る光の色と強さ */
  readonly glow = new THREE.Color(0, 0, 0);
  /** 画面の中心 (部屋の向きのまま、モデルの原点から) */
  readonly centre: THREE.Vector3;
  readonly model: Model;
  readonly screen: THREE.Object3D;
  private face: Face;
  private fresh = true;
  private frame: THREE.DataTexture;
  private osd: THREE.CanvasTexture;
  private osdText: string | null = null;
  private lamp: THREE.MeshStandardMaterial;
  private state: TvState | null = null;
  private target = new THREE.Color(0, 0, 0);
  private tick = 0;
  readonly buttons: { part: THREE.Object3D; z: number; press: number; want: number; held: number; send: (() => void) | null }[] = [];

  constructor(readonly kind: TvKind, link: Link, sfx: (at: THREE.Vector3, down: boolean) => void, grain: Grain) {
    const model = (this.model = models[SETS[kind].model]);
    this.centre = new THREE.Vector3(...SETS[kind].centre);
    this.face = SETS[kind].face();
    this.group = model.group;
    model.grain("shell", grain, SETS[kind].grain);
    this.frame = new THREE.DataTexture(new Uint8Array(754 * 480 * 4), 754, 480);
    // 横長の画面でも、字の形は変えない
    this.osd = canvas(kind === "wide" ? 854 : 640, 480, () => {});
    // 映像と同じく、上の行から並べる
    this.osd.flipY = false;
    this.osd.minFilter = THREE.LinearFilter;
    this.osd.generateMipmaps = false;
    this.setup(754, 480);
    const screen = (this.screen = model.dress("screen", this.face.material));
    // 前面のガラスの映り込み
    if (screen instanceof THREE.Mesh) {
      const glass = new THREE.Mesh(screen.geometry, new THREE.MeshPhysicalMaterial({ color: "#000", roughness: this.face.gloss, transparent: true, opacity: 0.05, blending: THREE.AdditiveBlending, depthWrite: false }));
      glass.position.z = 0.004;
      screen.add(glass);
    }

    // 操作部
    this.lamp = new THREE.MeshStandardMaterial({ color: "#300", emissive: "#ff2010", emissiveIntensity: 0.9 });
    model.dress("lamp", this.lamp);
    const button = (id: TvButton, name: string) => {
      const b = model.part(`button_${id}`);
      // ブラウン管の主電源は、押す音も含めて `audio.mains` が鳴らす
      const mains = id === "power" && kind === "crt";
      const e = { part: b, z: b.position.z, press: 0, want: 0, held: 0, send: REPEATS.has(id) ? () => link.tv(id) : null };
      this.buttons.push(e);
      const touch: Touch = {
        hint: () => name,
        press: () => {
          e.want = 1;
          e.held = 0;
          if (!mains) sfx(b.getWorldPosition(new THREE.Vector3()), true);
        },
        release: () => {
          e.want = 0;
          if (!mains) sfx(b.getWorldPosition(new THREE.Vector3()), false);
          // 押し続けて動かしたあとは、離したときの 1 回を足さない
          if (!e.send || e.held < REPEAT_AFTER) link.tv(id);
        },
      };
      touchable(b, touch);
    };
    button("power", say("テレビの電源", "TV power"));
    button("vol_up", say("音量を上げる", "Volume up"));
    button("vol_down", say("音量を下げる", "Volume down"));
    button("ch_up", say("チャンネルを進める", "Channel up"));
    button("ch_down", say("チャンネルを戻す", "Channel down"));
    button("bright_up", say("画面を明るくする", "Brightness up"));
    button("bright_down", say("画面を暗くする", "Brightness down"));
    button("input", say("ビデオ / テレビ", "Video / TV"));
  }

  private setup(w: number, h: number): void {
    this.frame.dispose();
    this.frame = new THREE.DataTexture(new Uint8Array(w * h * 4), w, h, THREE.RGBAFormat);
    this.frame.minFilter = this.frame.magFilter = THREE.LinearFilter;
    this.frame.needsUpdate = true;
  }

  show(f: Frame): void {
    if (this.frame.image.width !== f.width || this.frame.image.height !== f.height) this.setup(f.width, f.height);
    this.frame.image.data = f.pixels;
    this.frame.needsUpdate = true;
    this.fresh = true;
    // 部屋を照らす色: 画面全体をまばらに拾って平均する
    if (this.tick++ % 2 === 0) {
      let r = 0, g = 0, b = 0, n = 0;
      for (let i = 0; i < f.pixels.length; i += 4 * 1237) {
        r += (f.pixels[i] / 255) ** 2.35;
        g += (f.pixels[i + 1] / 255) ** 2.35;
        b += (f.pixels[i + 2] / 255) ** 2.35;
        n++;
      }
      this.target.setRGB(r / n, g / n, b / n, THREE.LinearSRGBColorSpace);
    }
  }

  /** 部屋を描く前に、届いた映像とテレビの文字を画面の光に直す */
  scan(renderer: THREE.WebGPURenderer, dt: number): void {
    this.face.render(renderer, this.frame, this.osd, this.fresh, dt);
    this.fresh = false;
  }

  setState(s: TvState, osd: string | null): void {
    this.state = s;
    this.face.set(s);
    this.lamp.emissive.set(s.power ? "#28ff50" : "#ff2010");
    this.lamp.color.set(s.power ? "#031" : "#300");
    if (osd !== this.osdText) {
      this.osdText = osd;
      const c = this.osd.image as HTMLCanvasElement;
      drawOsd(c.getContext("2d")!, c.width, c.height, osd ?? "", s.overscan);
      this.osd.needsUpdate = true;
      this.fresh = true;
    }
  }

  update(dt: number): void {
    const load = (this.target.r + this.target.g + this.target.b) / 3;
    const lit = this.face.update(dt, !!this.state?.power, load);
    const k = 1 - Math.exp(-dt / 0.045);
    this.glow.lerp(new THREE.Color().copy(this.target).addScalar(this.face.leak).multiplyScalar(lit), k);
    for (const b of this.buttons) {
      if (b.send && b.want) {
        const next = b.held < REPEAT_AFTER ? REPEAT_AFTER : b.held + REPEAT_EVERY - ((b.held - REPEAT_AFTER) % REPEAT_EVERY);
        b.held += dt;
        if (b.held >= next) b.send();
      }
      b.press += (b.want - b.press) * (1 - Math.exp(-dt / 0.03));
      b.part.position.z = b.z - 0.035 * b.press;
    }
  }
}
