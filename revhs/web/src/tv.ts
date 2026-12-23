// ブラウン管テレビ。絵はデッキ本体が受像機の復調まで済ませて送ってくるので、ここでは管面だけを受け持つ:
// 電子ビームの走査線、アパーチャグリル、管面の丸み、電源を入れてから温まるまでと、切ったときに縮む光。
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import { Beam, TUBE } from "./crt.ts";
import type { Frame, Link, TvButton, TvState } from "./link.ts";
import { type Touch, touchable } from "./touch.ts";
import { PRINT, canvas, mesh } from "./textures.ts";
import { say } from "./words.ts";

export const SCREEN = { w: 4.96, h: 3.72 };

const VERT = `
varying vec2 vUv;
varying vec3 vView;
varying vec3 vNormal2;
void main() {
  vUv = uv;
  vec4 p = modelViewMatrix * vec4(position, 1.0);
  vView = -p.xyz;
  vNormal2 = normalMatrix * normal;
  gl_Position = projectionMatrix * p;
}`;

const FRAG = `
uniform float uGrow, uBright, uWarm, uShrink, uSpot, uLoad, uTime;
varying vec2 vUv;
varying vec3 vView;
varying vec3 vNormal2;
${TUBE}

float corner(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - b + r;
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
  vec2 p = (vUv - 0.5) * 2.0;
  // 明るい絵では高圧が下がり、画面が少し膨らむ
  float grow = uGrow - 0.012 * uLoad + 0.10 * (1.0 - uWarm);
  vec2 q = p * grow;
  q.y /= max(uShrink, 0.002);
  q.x /= max(mix(1.0, uShrink * 8.0, step(uShrink, 0.12)), 0.004);
  vec2 uv = q * 0.5 + 0.5;
  float inside = step(abs(q.x), 1.0) * step(abs(q.y), 1.0);

  vec3 c = grille(scanlines(uv), vUv.x);
  // 管面のガラスの中で散る光
  c = mix(c, texture2D(tGlow, uv).rgb, 0.06) * 0.93;

  c *= inside * uBright * uWarm * uWarm * (1.0 + 2.2 * (1.0 - uShrink));
  // 電源を切ったあとに中央に残る光
  c += vec3(0.72, 0.86, 1.0) * uSpot * (exp(-dot(p * vec2(4.0, 3.0), p * vec2(4.0, 3.0)) * 26.0) * 5.0 + exp(-dot(p, p) * 9.0) * 0.12);

  // 消えた管面は真っ黒ではなく、暗い灰緑に見える
  vec3 n = normalize(vNormal2), v = normalize(vView);
  float rim = pow(1.0 - max(dot(n, v), 0.0), 3.0);
  c = c * 1.55 + vec3(0.0042, 0.0050, 0.0048) + rim * 0.01;
  float a = corner(p * vec2(1.3333, 1.0), vec2(1.3333, 1.0), 0.24);
  c *= smoothstep(0.004, -0.010, a) * (0.80 + 0.20 * smoothstep(0.0, -0.22, a));
  gl_FragColor = vec4(c, 1.0);
}`;

/** 5×7 ドットの文字 (テレビの内蔵文字) */
const DOTS: Record<string, string> = {
  "0": "7c8282827c", "1": "0042fe0200", "2": "4e92929262", "3": "44829292 6c".replace(" ", ""), "4": "182848fe08",
  "5": "e4a2a2a29c", "6": "3c5292920c", "7": "808e90a0c0", "8": "6c9292926c", "9": "609292947 8".replace(" ", ""),
  V: "f80402 04f8".replace(" ", ""), I: "0082fe8200", D: "fe8282827c", E: "fe92929282", O: "7c8282827c", L: "fe02020202",
  M: "fe403040fe", U: "fc020202fc", T: "8080fe8080", B: "fe9292926c", R: "fe90989462", G: "7c8292925e", H: "fe101010fe", S: "649292924c", "-": "1010101010",
  A: "7e8888887e", C: "7c82828244", N: "fe201008fe", J: "040282fc80", K: "fe10284482", X: "c6281028c6",
  "%": "c4c8102646", ">": "8244281000", "<": "0010284482", ":": "006c6c0000", " ": "0000000000",
};

/**
 * 1 文字を描く。`dot` は 1 ドットの大きさ (偶数)。
 * 文字発生器 SAA5050 と同じく、斜めだけでつながる 2 ドットの角を半ドットで埋めて、斜めの線を滑らかにする
 */
function drawGlyph(g: CanvasRenderingContext2D, bits: string, x: number, y: number, dot: number): void {
  const on = (i: number, j: number) => i >= 0 && i < 5 && j >= 0 && j < 7 && (parseInt(bits.slice(i * 2, i * 2 + 2), 16) & (0x80 >> j)) !== 0;
  const half = dot / 2;
  for (let j = 0; j < 7; j++) for (let i = 0; i < 5; i++) {
    if (on(i, j)) {
      g.fillRect(x + i * dot, y + j * dot, dot, dot);
      continue;
    }
    // 消えているドットの四隅: 隣り合う 2 辺が点いていて、その間の角が消えていれば埋める
    for (const dy of [-1, 1]) for (const dx of [-1, 1]) {
      if (on(i + dx, j) && on(i, j + dy) && !on(i + dx, j + dy)) g.fillRect(x + i * dot + (dx > 0 ? half : 0), y + j * dot + (dy > 0 ? half : 0), half, half);
    }
  }
}

/** テレビのメニュー。1 行目が題、2 行目が選んでいる項目 */
function drawMenu(g: CanvasRenderingContext2D, title: string, row: string): void {
  // 後ろの絵や、デッキのメニューと重なっても読めるように、地を黒くする
  g.fillStyle = "#000";
  g.fillRect(56, 120, 528, 240);
  g.fillStyle = "#fff";
  const put = (text: string, y: number) => [...text].forEach((c, i) => drawGlyph(g, DOTS[c] ?? DOTS[" "], 80 + i * 24, y, 4));
  put(title, 140);
  put(row, 192);
  // 目盛り: 真ん中が 0、左がアンダースキャン、右がオーバースキャン
  const at = (row.includes("UNDER") ? -1 : 1) * +/(\d+)%/.exec(row)![1];
  for (let i = -12; i <= 12; i++) {
    const tall = i === at ? 28 : i === 0 ? 16 : 6;
    g.fillRect(320 + i * 16 - 2, 248 - tall / 2, i === at ? 8 : 4, tall);
  }
  put("< >:ADJUST OK:RESET", 284);
  put("BACK:EXIT", 320);
}

function drawOsd(g: CanvasRenderingContext2D, w: number, h: number, text: string): void {
  g.clearRect(0, 0, w, h);
  const [title, row] = text.split("\n");
  if (row) return drawMenu(g, title, row);
  g.fillStyle = "#fff";
  const dot = text.length <= 2 ? 8 : 4;
  let x = w - 44 - text.length * dot * 6;
  for (const c of text) {
    drawGlyph(g, DOTS[c] ?? DOTS[" "], x, 40, dot);
    x += dot * 6;
  }
  const level = /^(?:VOL|BRIGHT)\s+(\d+)$/.exec(text);
  if (level) for (let i = 0; i < 30; i++) g.fillRect(w - 44 - (30 - i) * 7, 84, i < +level[1] ? 4 : 1, 16);
}

/** 押し続けると繰り返すボタンと、繰り返し始めるまでと間隔 [秒] */
const REPEATS = new Set<TvButton>(["vol_up", "vol_down", "bright_up", "bright_down"]);
const REPEAT_AFTER = 0.45, REPEAT_EVERY = 0.09;

export class Television {
  readonly group = new THREE.Group();
  /** 画面から部屋に出る光の色と強さ */
  readonly glow = new THREE.Color(0, 0, 0);
  private uniforms: Record<string, THREE.IUniform>;
  private beam = new Beam();
  private fresh = true;
  private frame: THREE.DataTexture;
  private osd: THREE.CanvasTexture;
  private osdText: string | null = null;
  private lamp: THREE.MeshStandardMaterial;
  private state: TvState | null = null;
  private target = new THREE.Color(0, 0, 0);
  private tick = 0;
  readonly screen: THREE.Mesh;
  readonly buttons: { mesh: THREE.Mesh; press: number; want: number; held: number; send: (() => void) | null }[] = [];

  constructor(link: Link, sfx: (at: THREE.Vector3, down: boolean) => void, grain: THREE.Texture) {
    const shell = new THREE.MeshStandardMaterial({ color: "#26272a", roughness: 0.58, bumpMap: grain, bumpScale: 0.6 });
    const gloss = new THREE.MeshStandardMaterial({ color: "#0c0d0e", roughness: 0.32 });
    const add = (g: THREE.BufferGeometry, m: THREE.Material | THREE.Material[], x: number, y: number, z: number) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      this.group.add(o);
      return o;
    };
    const W = 6.5, H = 5.0, cy = 2.95, cx = 0;

    // 前枠: 管面の形に開けた、厚みのある枠
    const face = new THREE.Shape();
    const round = (s: THREE.Path, w: number, h: number, r: number, y = 0) => {
      const [x1, y1] = [w / 2 - r, h / 2 - r];
      s.moveTo(-x1, y - h / 2).lineTo(x1, y - h / 2).absarc(x1, y - y1, r, -Math.PI / 2, 0, false);
      s.lineTo(w / 2, y + y1).absarc(x1, y + y1, r, 0, Math.PI / 2, false);
      s.lineTo(-x1, y + h / 2).absarc(-x1, y + y1, r, Math.PI / 2, Math.PI, false);
      s.lineTo(-w / 2, y - y1).absarc(-x1, y - y1, r, Math.PI, Math.PI * 1.5, false);
    };
    round(face, W, H + 0.6, 0.34, -0.3);
    const hole = new THREE.Path();
    round(hole, SCREEN.w + 0.03, SCREEN.h + 0.03, 0.46, 0.22);
    face.holes.push(hole);
    const front = new THREE.ExtrudeGeometry(face, { depth: 0.42, bevelEnabled: true, bevelSize: 0.05, bevelThickness: 0.05, bevelSegments: 3, curveSegments: 28 });
    add(front, shell, cx, cy, 1.78);
    // 管面のまわりの黒い縁
    const ring = new THREE.Shape();
    round(ring, SCREEN.w + 0.34, SCREEN.h + 0.34, 0.62, 0);
    const ringHole = new THREE.Path();
    round(ringHole, SCREEN.w - 0.06, SCREEN.h - 0.06, 0.46, 0);
    ring.holes.push(ringHole);
    add(new THREE.ExtrudeGeometry(ring, { depth: 0.03, bevelEnabled: true, bevelSize: 0.03, bevelThickness: 0.03, bevelSegments: 2, curveSegments: 28 }), gloss, cx, cy + 0.22, 2.24);
    add(new THREE.PlaneGeometry(SCREEN.w + 0.5, SCREEN.h + 0.5), new THREE.MeshBasicMaterial({ color: "#020202" }), cx, cy + 0.22, 1.83);

    // 後ろへすぼまる胴
    const back = new THREE.CylinderGeometry(1, 1, 1, 4, 1);
    back.rotateY(Math.PI / 4).rotateX(Math.PI / 2);
    const p = back.attributes.position;
    for (let i = 0; i < p.count; i++) {
      const rear = p.getZ(i) < 0;
      p.setXYZ(i, Math.sign(p.getX(i)) * (rear ? 1.9 : W / 2 - 0.08), (rear ? -0.35 : -0.3) + Math.sign(p.getY(i)) * (rear ? 1.6 : (H + 0.6) / 2 - 0.08), rear ? -2.1 : 1.8);
    }
    back.computeVertexNormals();
    add(back, shell, cx, cy, 0);

    // 左右のスピーカー
    const holes = mesh();
    holes.repeat.set(6, 42);
    const grille = new THREE.MeshStandardMaterial({ map: holes, roughness: 0.8 });
    for (const s of [-1, 1]) add(new THREE.PlaneGeometry(0.40, 3.5), grille, s * 2.98, cy + 0.22, 2.255);

    const badge = canvas(512, 96, (g, w, h) => {
      g.clearRect(0, 0, w, h);
      g.fillStyle = "#c9cbce";
      g.font = `600 58px ${PRINT}`;
      g.textAlign = "center";
      g.textBaseline = "middle";
      g.letterSpacing = "14px";
      g.fillText("RARVS", w / 2, h / 2);
    });
    add(new THREE.PlaneGeometry(0.9, 0.17), new THREE.MeshStandardMaterial({ map: badge, transparent: true, metalness: 0.6, roughness: 0.35 }), 0, 0.72, 2.252);

    // 管面: 球の一部
    const tube = new THREE.PlaneGeometry(SCREEN.w, SCREEN.h, 48, 36);
    const tp = tube.attributes.position;
    // これより丸くすると、四隅が奥の黒い板に潜って欠ける
    const R = 13;
    for (let i = 0; i < tp.count; i++) {
      const [x, y] = [tp.getX(i), tp.getY(i)];
      tp.setZ(i, Math.sqrt(R * R - x * x - y * y) - R);
    }
    tube.computeVertexNormals();
    this.frame = new THREE.DataTexture(new Uint8Array(754 * 480 * 4), 754, 480);
    this.osd = canvas(640, 480, () => {});
    this.osd.minFilter = THREE.LinearFilter;
    this.uniforms = {
      tEnergy: { value: this.beam.energy },
      tWidth: { value: this.beam.width },
      tGlow: { value: this.beam.glow },
      uSize: { value: new THREE.Vector2(754, 480) },
      uGrow: { value: 1 },
      uBright: { value: 1 },
      uWarm: { value: 0 },
      uShrink: { value: 1 },
      uSpot: { value: 0 },
      uLoad: { value: 0 },
      uTime: { value: 0 },
    };
    this.setup(754, 480);
    this.screen = new THREE.Mesh(tube, new THREE.ShaderMaterial({ uniforms: this.uniforms, vertexShader: VERT, fragmentShader: FRAG }));
    this.screen.position.set(cx, cy + 0.22, 2.27);
    this.group.add(this.screen);
    // 前面のガラスの映り込み
    const glass = new THREE.Mesh(tube, new THREE.MeshPhysicalMaterial({ color: "#000", roughness: 0.3, transparent: true, opacity: 0.05, blending: THREE.AdditiveBlending, depthWrite: false }));
    glass.position.copy(this.screen.position).z += 0.004;
    this.group.add(glass);

    // 操作部
    this.lamp = new THREE.MeshStandardMaterial({ color: "#300", emissive: "#ff2010", emissiveIntensity: 0.9 });
    add(new THREE.CircleGeometry(0.028, 16), this.lamp, 2.42, 0.72, 2.253);
    const button = (id: TvButton, x: number, w: number, label: string, name: string) => {
      const b = add(new RoundedBoxGeometry(w, 0.16, 0.12, 3, 0.03), gloss, x, 0.72, 2.26);
      const e = { mesh: b, press: 0, want: 0, held: 0, send: REPEATS.has(id) ? () => link.tv(id) : null };
      this.buttons.push(e);
      const touch: Touch = {
        hint: () => name,
        press: () => {
          e.want = 1;
          e.held = 0;
          if (id !== "power") sfx(b.getWorldPosition(new THREE.Vector3()), true);
        },
        release: () => {
          e.want = 0;
          if (id !== "power") sfx(b.getWorldPosition(new THREE.Vector3()), false);
          // 押し続けて動かしたあとは、離したときの 1 回を足さない
          if (!e.send || e.held < REPEAT_AFTER) link.tv(id);
        },
      };
      touchable(b, touch);
      const text = canvas(192, 48, (g, cw, ch) => {
        g.clearRect(0, 0, cw, ch);
        g.fillStyle = "#b9bbbd";
        g.font = `26px ${PRINT}`;
        g.textAlign = "center";
        g.textBaseline = "middle";
        g.fillText(label, cw / 2, ch / 2);
      });
      add(new THREE.PlaneGeometry(0.44, 0.11), new THREE.MeshStandardMaterial({ map: text, transparent: true, roughness: 0.6 }), x, 0.555, 2.253);
    };
    button("power", 2.74, 0.36, "POWER", say("テレビの電源", "TV power"));
    button("vol_up", 1.98, 0.24, "VOL +", say("音量を上げる", "Volume up"));
    button("vol_down", 1.68, 0.24, "VOL −", say("音量を下げる", "Volume down"));
    button("ch_up", 1.30, 0.24, "CH ∧", say("チャンネルを進める", "Channel up"));
    button("ch_down", 1.00, 0.24, "CH ∨", say("チャンネルを戻す", "Channel down"));
    button("bright_up", -0.68, 0.24, "BRIGHT +", say("画面を明るくする", "Brightness up"));
    button("bright_down", -1.02, 0.24, "BRIGHT −", say("画面を暗くする", "Brightness down"));
    button("input", -1.4, 0.36, "INPUT", say("ビデオ 1 / ビデオ 2 / テレビ", "Video 1 / Video 2 / TV"));
  }

  private setup(w: number, h: number): void {
    this.frame.dispose();
    this.frame = new THREE.DataTexture(new Uint8Array(w * h * 4), w, h, THREE.RGBAFormat);
    this.frame.minFilter = this.frame.magFilter = THREE.LinearFilter;
    this.frame.flipY = true;
    this.frame.needsUpdate = true;
    this.uniforms.uSize.value.set(w, h);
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

  /** 部屋を描く前に、届いた映像とテレビの文字をビームの走査に直す */
  scan(renderer: THREE.WebGLRenderer): void {
    if (!this.fresh) return;
    this.fresh = false;
    this.beam.render(renderer, this.frame, this.osd);
  }

  setState(s: TvState, osd: string | null): void {
    this.state = s;
    // 12 目盛りで 2 倍。真ん中 (15) が標準
    this.uniforms.uBright.value = 2 ** ((s.brightness - 15) / 12);
    // 絵を広げるほど、端が枠に隠れる
    this.uniforms.uGrow.value = 1 - s.overscan / 100;
    this.lamp.emissive.set(s.power ? "#28ff50" : "#ff2010");
    this.lamp.color.set(s.power ? "#031" : "#300");
    if (osd !== this.osdText) {
      this.osdText = osd;
      const c = this.osd.image as HTMLCanvasElement;
      drawOsd(c.getContext("2d")!, c.width, c.height, osd ?? "");
      this.osd.needsUpdate = true;
      this.fresh = true;
    }
  }

  update(dt: number): void {
    const u = this.uniforms;
    const on = !!this.state?.power;
    if (on) {
      // ヒーターが温まるにつれて、ゆっくり明るくなる
      u.uShrink.value = 1;
      u.uSpot.value = 0;
      u.uWarm.value += (1 - u.uWarm.value) * (1 - Math.exp(-dt / (u.uWarm.value < 0.03 ? 6 : 0.55)));
      if (u.uWarm.value < 0.03) u.uWarm.value = Math.min(0.031, u.uWarm.value + dt * 0.04);
    } else if (u.uWarm.value > 0) {
      u.uShrink.value *= Math.exp(-dt / 0.028);
      if (u.uShrink.value < 0.004) {
        u.uSpot.value = u.uWarm.value;
        u.uWarm.value = 0;
      }
    } else {
      u.uShrink.value = 1;
      u.uSpot.value *= Math.exp(-dt / 0.32);
    }
    const k = 1 - Math.exp(-dt / 0.045);
    const lit = on ? u.uWarm.value ** 2 * u.uBright.value : 0;
    this.glow.lerp(new THREE.Color().copy(this.target).multiplyScalar(lit), k);
    u.uLoad.value += ((this.target.r + this.target.g + this.target.b) / 3 - u.uLoad.value) * (1 - Math.exp(-dt / 0.12));
    for (const b of this.buttons) {
      if (b.send && b.want) {
        const next = b.held < REPEAT_AFTER ? REPEAT_AFTER : b.held + REPEAT_EVERY - ((b.held - REPEAT_AFTER) % REPEAT_EVERY);
        b.held += dt;
        if (b.held >= next) b.send();
      }
      b.press += (b.want - b.press) * (1 - Math.exp(-dt / 0.03));
      b.mesh.position.z = 2.26 - 0.035 * b.press;
    }
  }
}
