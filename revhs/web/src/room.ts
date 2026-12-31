// 部屋。壁、台、床の灯り、時刻で変わるブラインド越しの光。
import * as THREE from "three/webgpu";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { type Daylight, daylight } from "./daylight.ts";
import { models } from "./model.ts";
import { settings } from "./quality.ts";
import { HAND, blinds, canvas } from "./textures.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";

/** 壁の付箋の文字 */
export const MEMO = say("見たら\n巻き戻して\n棚へ返す!", "Rewind it,\nthen put it\nback!");

/** 台の上面の高さ */
export const BOARD = 4.2;

export class Room {
  readonly group: THREE.Group;
  readonly bead: THREE.Object3D;
  /** 壁の付箋 */
  readonly note: THREE.Object3D;
  lit = false;
  private lamp: THREE.PointLight;
  private bulb: THREE.MeshStandardMaterial;
  /** ブラインド越しの、窓の外の光 */
  private beam: THREE.SpotLight;
  private day: Daylight = { beam: new THREE.Color(), strength: 0, sky: new THREE.Color(), fill: 0 };
  private sky: THREE.HemisphereLight;
  private screen: THREE.SpotLight;
  private bounce: THREE.PointLight;
  private beadLight: THREE.MeshStandardMaterial;
  readonly cord: THREE.Object3D;
  /** ひもの、引いていないときの高さ */
  private hang: number;
  private level = 0;
  private pull = 0;
  private peel = 0;
  private odd = false;

  constructor(private scene: THREE.Scene, renderer: THREE.WebGPURenderer, tv: THREE.Vector3, onCord: () => void) {
    const env = new THREE.PMREMGenerator(renderer);
    scene.environment = env.fromScene(new RoomEnvironment(), 0.04).texture;
    env.dispose();
    scene.background = new THREE.Color("#030304");
    const model = models.room;
    this.group = model.group;
    scene.add(this.group);

    // 床の灯り
    this.bulb = new THREE.MeshStandardMaterial({ color: "#d8c39a", emissive: "#ffb768", emissiveIntensity: 0, side: THREE.DoubleSide, roughness: 0.9 });
    model.dress("lamp_shade", this.bulb);
    this.lamp = new THREE.PointLight("#ffb46a", 0, 0, 2);
    model.part("lamp_light").getWorldPosition(this.lamp.position);
    this.lamp.castShadow = settings.shadow > 0;
    if (settings.shadow) this.lamp.shadow.mapSize.set(settings.shadow, settings.shadow);
    this.lamp.shadow.bias = -0.002;
    this.lamp.shadow.normalBias = 0.03;
    this.lamp.shadow.radius = 5;
    this.lamp.shadow.camera.near = 0.3;
    this.lamp.shadow.camera.far = 30;
    this.group.add(this.lamp);

    // ひもスイッチ
    this.cord = model.part("cord");
    this.hang = this.cord.position.y;
    this.beadLight = new THREE.MeshStandardMaterial({ color: "#e8dfc8", emissive: "#bfffd0", emissiveIntensity: 0.9, roughness: 0.4 });
    this.bead = model.dress("cord_bead", this.beadLight);
    const reach = new THREE.Mesh(new THREE.BoxGeometry(0.7, 2.2, 0.5), new THREE.MeshBasicMaterial({ visible: false }));
    reach.position.y = -1.0;
    this.cord.add(reach);
    touchable(this.cord, { hint: () => say("灯りのひも", "Lamp cord"), click: onCord });

    this.beam = new THREE.SpotLight("#fff", 0, 0, 0.30, 0.4, 0);
    this.beam.position.set(17, 17, 24);
    this.beam.target.position.set(1.5, 9.6, 0);
    this.beam.map = blinds();
    this.beam.castShadow = settings.shadow > 0;
    // ブラインドの形を映す向きも、影の縦横比から決まる。影を落とさないときも 0 にはしない
    if (settings.shadow) this.beam.shadow.mapSize.set(settings.shadow, settings.shadow);
    this.beam.shadow.camera.near = 8;
    this.beam.shadow.camera.far = 50;
    this.beam.shadow.bias = -0.0015;
    this.beam.shadow.normalBias = 0.04;
    this.group.add(this.beam, this.beam.target);

    this.lamp.shadow.autoUpdate = this.beam.shadow.autoUpdate = false;

    this.sky = new THREE.HemisphereLight("#fff", "#4a3a2c", 0);
    this.group.add(this.sky);

    // 画面の光: 手前へ直接出るぶんと、部屋に当たって返ってくるぶん
    this.screen = new THREE.SpotLight("#fff", 0, 0, 1.35, 0.9, 1.6);
    this.face(tv);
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
    this.note = model.dress("note", new THREE.MeshStandardMaterial({ map: memo, roughness: 0.9 }));
  }

  /** 画面の光が出るところ (テレビの画面の中心) を決める */
  face(tv: THREE.Vector3): void {
    this.screen.position.copy(tv).z += 0.1;
    this.screen.target.position.copy(tv).add(new THREE.Vector3(0, -3.4, 6));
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

  /** `glow` は画面の光、`hour` は部屋の時刻 */
  update(dt: number, glow: THREE.Color, hour: number): void {
    const day = this.day;
    daylight(hour, day);
    this.beam.color.copy(day.beam);
    this.beam.intensity = day.strength;
    const want = this.lit ? 1 : 0;
    this.level += (want - this.level) * (1 - Math.exp(-dt / 0.09));
    this.pull *= Math.exp(-dt / 0.10);
    this.peel *= Math.exp(-dt / 0.14);
    this.note.rotation.x = -0.75 * this.peel;
    this.cord.position.y = this.hang - 0.28 * this.pull;
    this.lamp.intensity = 88 * this.level;
    // 描画命令の大半は影なので、2 つの灯りの影を 1 コマずつ交互に描き直す。消えている灯りの影は描かない
    this.odd = !this.odd;
    if (this.odd) this.lamp.shadow.needsUpdate = this.level > 0.001;
    else this.beam.shadow.needsUpdate = true;
    this.bulb.emissiveIntensity = 0.85 * this.level;
    this.beadLight.emissiveIntensity = 0.12 + 0.8 * (1 - this.level);
    this.sky.color.copy(day.sky);
    this.sky.intensity = 0.03 + 0.62 * this.level + 1.5 * day.fill;
    this.scene.environmentIntensity = 0.02 + 0.20 * this.level + 0.28 * day.fill;
    const peak = Math.max(glow.r, glow.g, glow.b, 1e-5);
    const color = new THREE.Color(glow.r / peak, glow.g / peak, glow.b / peak);
    this.screen.color.copy(color);
    this.screen.intensity = peak * 60;
    this.bounce.color.copy(color);
    this.bounce.intensity = peak * 26;
  }
}
