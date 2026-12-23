// リモコン。台の上に置いてあり、取り上げると手元 (画面の右下) に来る。
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import type { DeckButton, Link, TvButton } from "./link.ts";
import { PRINT, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

const W = 0.56, H = 0.16, L = 1.95;

type Key = [x: number, y: number, w: number, h: number, label: string, name: string, send: ["deck", DeckButton] | ["tv", TvButton], color?: string];

const KEYS: Key[] = [
  [-0.16, 0.80, 0.13, 0.085, "TV", say("テレビの電源", "TV power"), ["tv", "power"], "#b23a26"],
  [0.0, 0.80, 0.13, 0.085, "INPUT", say("ビデオ / テレビ", "Video / TV"), ["tv", "input"]],
  [0.16, 0.80, 0.13, 0.085, "VCR", say("デッキの電源", "Deck power"), ["deck", "power"], "#b23a26"],
  [-0.14, 0.60, 0.17, 0.11, "CH ∧", say("チャンネルを進める", "Channel up"), ["tv", "ch_up"]],
  [-0.14, 0.42, 0.17, 0.11, "CH ∨", say("チャンネルを戻す", "Channel down"), ["tv", "ch_down"]],
  [0.14, 0.60, 0.17, 0.11, "VOL +", say("音量を上げる", "Volume up"), ["tv", "vol_up"]],
  [0.14, 0.42, 0.17, 0.11, "VOL −", say("音量を下げる", "Volume down"), ["tv", "vol_down"]],
  [0.0, 0.26, 0.13, 0.07, "MUTE", say("消音", "Mute"), ["tv", "mute"]],
  [0.0, 0.04, 0.17, 0.13, "PLAY", say("再生", "Play"), ["deck", "play"], "#5f7f8f"],
  [-0.18, 0.04, 0.13, 0.11, "REW", say("巻き戻し", "Rewind"), ["deck", "rew"]],
  [0.18, 0.04, 0.13, 0.11, "FF", say("早送り", "Fast forward"), ["deck", "ff"]],
  [-0.09, -0.16, 0.15, 0.10, "STOP", say("停止", "Stop"), ["deck", "stop"]],
  [0.09, -0.16, 0.15, 0.10, "PAUSE", say("一時停止", "Pause"), ["deck", "pause"]],
  [-0.17, -0.38, 0.12, 0.075, "TRK −", say("トラッキング −", "Tracking −"), ["deck", "track_down"]],
  [0.0, -0.38, 0.12, 0.075, "TRK +", say("トラッキング +", "Tracking +"), ["deck", "track_up"]],
  [0.17, -0.38, 0.12, 0.075, "DISP", say("表示の切り替え", "Display"), ["deck", "display"]],
  [-0.17, -0.55, 0.12, 0.075, "RESET", say("カウンタを 0 に", "Counter reset"), ["deck", "reset"]],
  [0.17, -0.55, 0.12, 0.075, "EJECT", say("取り出し", "Eject"), ["deck", "eject"]],
];

export class Remote {
  /** 上面が +Y、先端が -Z */
  readonly group = new THREE.Group();
  held = false;
  private rest = new THREE.Vector3();
  private restTurn = new THREE.Quaternion();
  private keys: { mesh: THREE.Mesh; y: number; press: number; want: number }[] = [];
  private led: THREE.MeshStandardMaterial;
  private flash = 0;

  constructor(link: Link, at: THREE.Vector3, sfx: (at: THREE.Vector3, down: boolean) => void, onBody: () => void, grain: THREE.Texture) {
    this.rest.copy(at).y += H / 2;
    this.restTurn.setFromEuler(new THREE.Euler(0, -0.32, 0));
    this.group.position.copy(this.rest);
    this.group.quaternion.copy(this.restTurn);
    const add = (g: THREE.BufferGeometry, m: THREE.Material | THREE.Material[], x: number, y: number, z: number, to: THREE.Object3D = this.group) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };
    add(new RoundedBoxGeometry(W, H, L, 5, 0.06), new THREE.MeshStandardMaterial({ color: "#232528", roughness: 0.55, bumpMap: grain, bumpScale: 0.3 }), 0, 0, 0);
    add(new RoundedBoxGeometry(W * 0.7, H * 0.55, 0.06, 3, 0.02), new THREE.MeshPhysicalMaterial({ color: "#1c0507", roughness: 0.1, clearcoat: 1 }), 0, 0, -L / 2 + 0.01);
    const print = canvas(560, 1900, (g, w, h) => {
      g.clearRect(0, 0, w, h);
      const X = (x: number) => (x / 0.56 + 0.5) * w, Y = (y: number) => (0.5 - y / 1.9) * h;
      g.textAlign = "center";
      g.textBaseline = "middle";
      g.fillStyle = "#c6c8ca";
      g.font = `600 30px ${PRINT}`;
      for (const [x, y, , bh, label] of KEYS) g.fillText(label, X(x), Y(y - bh / 2 - 0.028));
      g.font = `700 52px ${PRINT}`;
      g.letterSpacing = "4px";
      g.fillText("reVHS", X(0), Y(-0.75));
      g.font = `500 21px ${PRINT}`;
      g.letterSpacing = "2px";
      g.fillText("REMOTE CONTROLLER", X(0), Y(-0.80));
    });
    add(new THREE.PlaneGeometry(0.56, 1.9).rotateX(-Math.PI / 2), new THREE.MeshStandardMaterial({ map: print, transparent: true, roughness: 0.6 }), 0, H / 2 + 0.002, 0).castShadow = false;
    this.led = new THREE.MeshStandardMaterial({ color: "#300", emissive: "#ff2412", emissiveIntensity: 0 });
    add(new THREE.CylinderGeometry(0.014, 0.014, 0.01, 12), this.led, 0, H / 2 + 0.003, -0.90);

    const soft = new Map<string, THREE.MeshStandardMaterial>();
    for (const [x, y, w, h, , name, [to, id], color = "#6a6e72"] of KEYS) {
      if (!soft.has(color)) soft.set(color, new THREE.MeshStandardMaterial({ color, roughness: 0.85, emissive: color, emissiveIntensity: 0.10 }));
      const top = H / 2 + 0.02;
      const b = add(new RoundedBoxGeometry(w, 0.06, h, 3, 0.022), soft.get(color)!, x, top, -y);
      const e = { mesh: b, y: top, press: 0, want: 0 };
      this.keys.push(e);
      const where = () => b.getWorldPosition(new THREE.Vector3());
      touchable(b, {
        hint: () => (this.held ? name : ""),
        off: () => !this.held,
        press: () => {
          e.want = 1;
          this.flash = 1;
          sfx(where(), true);
          to === "deck" ? link.deck(id as DeckButton) : link.tv(id as TvButton);
        },
        release: () => {
          e.want = 0;
          sfx(where(), false);
        },
      });
    }
    touchable(this.group, { hint: () => (this.held ? say("リモコンを置く", "Put the remote down") : say("リモコン", "Remote control")), click: onBody });
  }

  update(dt: number, camera: THREE.PerspectiveCamera): void {
    let p = this.rest, q = this.restTurn;
    if (this.held) {
      // 画面の右下。視野の広さに合わせて、端からはみ出さない位置に持つ
      const z = 4.5;
      const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2)) * z;
      const side = Math.min(half * camera.aspect - 0.42, half * 1.45);
      p = camera.localToWorld(new THREE.Vector3(side, -half + 0.86, -z));
      const turn = new THREE.Quaternion().setFromEuler(new THREE.Euler(Math.PI / 2 - 0.22, 0, 0.06, "ZXY"));
      q = camera.quaternion.clone().multiply(turn);
    }
    const k = 1 - Math.exp(-dt / 0.07);
    this.group.position.lerp(p, k);
    this.group.quaternion.slerp(q, k);
    this.flash *= Math.exp(-dt / 0.12);
    this.led.emissiveIntensity = this.flash > 0.1 ? 3 : 0;
    for (const b of this.keys) {
      b.press += (b.want - b.press) * (1 - Math.exp(-dt / 0.025));
      b.mesh.position.y = b.y - 0.022 * b.press;
    }
  }
}
