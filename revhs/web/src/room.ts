// 夜の部屋。壁、台、床の灯り、ブラインド越しの月明かり。
import * as THREE from "three";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { HAND, PRINT, blinds, canvas, wallpaper, wood } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

/** 壁の付箋の文字 */
export const MEMO = say("見たら\n巻き戻して\n棚へ返す!", "Rewind it,\nthen put it\nback!");

/** 台の上面の高さ */
export const BOARD = 4.2;
const LAMP = new THREE.Vector3(-8.3, 10.2, 2.6);

export class Room {
  readonly group = new THREE.Group();
  readonly bead: THREE.Mesh;
  /** 壁の付箋 */
  readonly note: THREE.Mesh;
  lit = false;
  private lamp: THREE.PointLight;
  private bulb: THREE.MeshStandardMaterial;
  private moon: THREE.SpotLight;
  private sky: THREE.HemisphereLight;
  private screen: THREE.SpotLight;
  private bounce: THREE.PointLight;
  private beadLight: THREE.MeshStandardMaterial;
  private cord: THREE.Group;
  private level = 0;
  private pull = 0;
  private peel = 0;

  constructor(private scene: THREE.Scene, renderer: THREE.WebGLRenderer, tv: THREE.Vector3, onCord: () => void) {
    const env = new THREE.PMREMGenerator(renderer);
    scene.environment = env.fromScene(new RoomEnvironment(), 0.04).texture;
    env.dispose();
    scene.background = new THREE.Color("#030304");
    scene.add(this.group);

    const add = (g: THREE.BufferGeometry, m: THREE.Material | THREE.Material[], x: number, y: number, z: number, to: THREE.Object3D = this.group) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };
    const repeat = (t: THREE.Texture, x: number, y: number) => {
      t.repeat.set(x, y);
      return t;
    };

    const paper = repeat(wallpaper(), 9, 12.5);
    add(new THREE.PlaneGeometry(46, 60), new THREE.MeshStandardMaterial({ map: paper, roughness: 0.95 }), 0, 30, 0).castShadow = false;
    const planks = repeat(wood(5, [52, 32, 20], [104, 68, 42]), 5, 12);
    const floor = add(new THREE.PlaneGeometry(46, 80).rotateX(-Math.PI / 2), new THREE.MeshStandardMaterial({ map: planks, roughness: 0.55 }), 0, 0, 40);
    floor.castShadow = false;
    add(new THREE.BoxGeometry(46, 0.8, 0.14), new THREE.MeshStandardMaterial({ color: "#3a2a1e", roughness: 0.6 }), 0, 0.4, 0.07);

    // 台
    const grainy = wood(9, [44, 25, 15], [112, 70, 40]);
    const board = new THREE.MeshStandardMaterial({ map: grainy, roughness: 0.42 });
    const dark = new THREE.MeshStandardMaterial({ color: "#0c0a09", roughness: 0.9 });
    const [L, R] = [-7.5, 8.4];
    const mid = (L + R) / 2, W = R - L;
    add(new THREE.BoxGeometry(W, 0.22, 5.9), board, mid, BOARD - 0.11, 3.15);
    add(new THREE.BoxGeometry(W - 0.3, 3.2, 5.4), board, mid, BOARD - 1.82, 3.05);
    for (const x of [L + 0.7, R - 0.7]) for (const z of [0.8, 5.4]) add(new THREE.CylinderGeometry(0.16, 0.10, 0.8, 16), dark, x, 0.4, z);
    // 引き戸
    const brass = new THREE.MeshStandardMaterial({ color: "#a88a52", metalness: 0.9, roughness: 0.35 });
    for (let i = 0; i < 4; i++) {
      const w = (W - 0.7) / 4;
      const x = L + 0.35 + w * (i + 0.5);
      add(new THREE.BoxGeometry(w - 0.06, 2.8, 0.08), board, x, BOARD - 1.8, 5.78);
      add(new THREE.CylinderGeometry(0.13, 0.13, 0.03, 28).rotateX(Math.PI / 2), brass, x + (i % 2 ? -1 : 1) * (w / 2 - 0.4), BOARD - 1.7, 5.83);
    }

    // 額
    const print = canvas(1200, 760, (g, w, h) => {
      g.fillStyle = "#e6dcc3";
      g.fillRect(0, 0, w, h);
      // 色の帯が斜めに走り、右端で走査線にほどける
      ["#c8432b", "#dd7f2c", "#e6b93f", "#4f8a5b", "#235f86"].forEach((c, i) => {
        g.fillStyle = c;
        for (let y = 0; y < 30; y += 3) {
          const reach = w - 60 - ((i * 53 + y * 37) % 170);
          g.fillRect(60, 120 + i * 34 + y, reach - 60, y > 14 && y % 6 ? 1.6 : 3);
        }
      });
      g.fillStyle = "#1d1b18";
      g.textBaseline = "alphabetic";
      g.font = `900 230px ${PRINT}`;
      g.letterSpacing = "-8px";
      g.fillText("reVHS", 48, 550);
      g.letterSpacing = "1px";
      g.font = `500 45px ${PRINT}`;
      g.fillText("Built on the RARVS Project", 60, 640);
    });
    add(new THREE.BoxGeometry(3.3, 2.14, 0.12), new THREE.MeshStandardMaterial({ color: "#17120e", roughness: 0.5 }), tv.x, 11.55, 0.08);
    add(new THREE.PlaneGeometry(3.06, 1.94), new THREE.MeshStandardMaterial({ map: print, roughness: 0.8 }), tv.x, 11.55, 0.145).castShadow = false;

    // 床の灯り
    const pole = new THREE.MeshStandardMaterial({ color: "#2a2622", metalness: 0.7, roughness: 0.4 });
    add(new THREE.CylinderGeometry(0.06, 0.06, 10.6, 16), pole, LAMP.x, 5.3, LAMP.z);
    add(new THREE.CylinderGeometry(1.0, 1.1, 0.14, 40), pole, LAMP.x, 0.07, LAMP.z);
    this.bulb = new THREE.MeshStandardMaterial({ color: "#d8c39a", emissive: "#ffb768", emissiveIntensity: 0, side: THREE.DoubleSide, roughness: 0.9 });
    const shade = add(new THREE.CylinderGeometry(0.85, 1.35, 1.7, 48, 1, true), this.bulb, LAMP.x, LAMP.y + 0.1, LAMP.z);
    shade.castShadow = false;
    this.lamp = new THREE.PointLight("#ffb46a", 0, 0, 2);
    this.lamp.position.copy(LAMP);
    this.lamp.castShadow = true;
    this.lamp.shadow.mapSize.set(1024, 1024);
    this.lamp.shadow.bias = -0.002;
    this.lamp.shadow.normalBias = 0.03;
    this.lamp.shadow.radius = 5;
    this.lamp.shadow.camera.near = 0.3;
    this.lamp.shadow.camera.far = 30;
    this.group.add(this.lamp);

    // ひもスイッチ
    this.cord = new THREE.Group();
    this.cord.position.set(LAMP.x + 0.75, LAMP.y - 0.7, LAMP.z + 0.7);
    add(new THREE.CylinderGeometry(0.012, 0.012, 1.5, 6), pole, 0, -0.75, 0, this.cord);
    this.beadLight = new THREE.MeshStandardMaterial({ color: "#e8dfc8", emissive: "#bfffd0", emissiveIntensity: 0.9, roughness: 0.4 });
    this.bead = add(new THREE.SphereGeometry(0.13, 24, 16), this.beadLight, 0, -1.6, 0, this.cord);
    const reach = new THREE.Mesh(new THREE.BoxGeometry(0.7, 2.2, 0.5), new THREE.MeshBasicMaterial({ visible: false }));
    reach.position.y = -1.0;
    this.cord.add(reach);
    this.group.add(this.cord);
    touchable(this.cord, { hint: () => say("灯りのひも", "Lamp cord"), click: onCord });

    this.moon = new THREE.SpotLight("#7f9fc8", 0, 0, 0.30, 0.4, 0);
    this.moon.position.set(17, 17, 24);
    this.moon.target.position.set(1.5, 9.6, 0);
    this.moon.map = blinds();
    this.moon.castShadow = true;
    this.moon.shadow.mapSize.set(1024, 1024);
    this.moon.shadow.camera.near = 8;
    this.moon.shadow.camera.far = 50;
    this.moon.shadow.bias = -0.0015;
    this.moon.shadow.normalBias = 0.04;
    this.moon.intensity = 1.1;
    this.group.add(this.moon, this.moon.target);

    this.sky = new THREE.HemisphereLight("#8f9fb8", "#4a3a2c", 0.03);
    this.group.add(this.sky);

    // 画面の光: 手前へ直接出るぶんと、部屋に当たって返ってくるぶん
    this.screen = new THREE.SpotLight("#fff", 0, 0, 1.35, 0.9, 1.6);
    this.screen.position.copy(tv).z += 0.1;
    this.screen.target.position.copy(tv).add(new THREE.Vector3(0, -3.4, 6));
    this.group.add(this.screen, this.screen.target);
    this.bounce = new THREE.PointLight("#fff", 0, 0, 1.2);
    this.bounce.position.set(tv.x + 1.5, 8.5, 13);
    this.group.add(this.bounce);

    // メモ: 壁に貼った、操作の覚え書き
    const memo = canvas(420, 420, (g, w, h) => {
      g.fillStyle = "#e9dc8f";
      g.fillRect(0, 0, w, h);
      g.fillStyle = "#33302a";
      g.font = `50px ${HAND}`;
      MEMO.split("\n").forEach((t, i) => g.fillText(t, 40, 120 + i * 84));
    });
    // 上の端だけが壁に付いている
    const sheet = new THREE.PlaneGeometry(0.72, 0.72).translate(0, -0.36, 0);
    this.note = add(sheet, new THREE.MeshStandardMaterial({ map: memo, roughness: 0.9 }), 0.22, 10.76, 0.02);
    this.note.rotation.z = -0.05;
    this.note.castShadow = false;
  }

  /** ひもを引いて、灯りをつける・消す */
  toggle(): void {
    this.lit = !this.lit;
    this.pull = 1;
  }

  /** 付箋の下の端を、指でめくる */
  flip(): void {
    this.peel = 1;
  }

  update(dt: number, glow: THREE.Color): void {
    const want = this.lit ? 1 : 0;
    this.level += (want - this.level) * (1 - Math.exp(-dt / 0.09));
    this.pull *= Math.exp(-dt / 0.10);
    this.peel *= Math.exp(-dt / 0.14);
    this.note.rotation.x = -0.75 * this.peel;
    this.cord.position.y = LAMP.y - 0.7 - 0.28 * this.pull;
    this.lamp.intensity = 88 * this.level;
    this.bulb.emissiveIntensity = 0.85 * this.level;
    this.beadLight.emissiveIntensity = 0.12 + 0.8 * (1 - this.level);
    this.sky.intensity = 0.03 + 0.62 * this.level;
    this.scene.environmentIntensity = 0.02 + 0.20 * this.level;
    const peak = Math.max(glow.r, glow.g, glow.b, 1e-5);
    const color = new THREE.Color(glow.r / peak, glow.g / peak, glow.b / peak);
    this.screen.color.copy(color);
    this.screen.intensity = peak * 60;
    this.bounce.color.copy(color);
    this.bounce.intensity = peak * 26;
  }
}
