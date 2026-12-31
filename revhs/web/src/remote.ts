// リモコン。台の上に置いてあり、取り上げると手元 (画面の右下) に来る。
import * as THREE from "three";
import { Grasp } from "./grasp.ts";
import type { DeckButton, Link, TvButton } from "./link.ts";
import { models } from "./model.ts";
import { touchable } from "./touch.ts";
import { say } from "./words.ts";
import { type Grain } from "./textures.ts";

/** 置いたときの、台から中心までの高さ */
const HALF = 0.08;
/** 押し続けると繰り返すボタンと、繰り返し始めるまでと間隔 [秒] */
const REPEATS = new Set<string>(["up", "down", "left", "right"]);
const REPEAT_AFTER = 0.45, REPEAT_EVERY = 0.09;

type Key = [name: string, send: ["deck", DeckButton] | ["tv", TvButton]];

const KEYS: Key[] = [
  [say("テレビの電源", "TV power"), ["tv", "power"]],
  [say("ビデオ / テレビ", "Video / TV"), ["tv", "input"]],
  [say("デッキの電源", "Deck power"), ["deck", "power"]],
  [say("チャンネルを進める", "Channel up"), ["tv", "ch_up"]],
  [say("チャンネルを戻す", "Channel down"), ["tv", "ch_down"]],
  [say("音量を上げる", "Volume up"), ["tv", "vol_up"]],
  [say("音量を下げる", "Volume down"), ["tv", "vol_down"]],
  [say("消音", "Mute"), ["tv", "mute"]],
  [say("テレビのメニュー", "TV menu"), ["tv", "menu"]],
  [say("メニューの上へ", "Menu up"), ["deck", "up"]],
  [say("メニューの左へ・値を下げる", "Menu left, decrease"), ["deck", "left"]],
  [say("メニューを開く・決定", "Open the menu, select"), ["deck", "enter"]],
  [say("メニューの右へ・値を上げる", "Menu right, increase"), ["deck", "right"]],
  [say("メニューの下へ", "Menu down"), ["deck", "down"]],
  [say("メニューを戻る・閉じる", "Menu back, close"), ["deck", "back"]],
  [say("ビデオスイッチ (デッキ / ライン入力)", "Video switch (deck / line in)"), ["deck", "source"]],
  [say("再生", "Play"), ["deck", "play"]],
  [say("巻き戻し", "Rewind"), ["deck", "rew"]],
  [say("早送り", "Fast forward"), ["deck", "ff"]],
  [say("停止", "Stop"), ["deck", "stop"]],
  [say("一時停止", "Pause"), ["deck", "pause"]],
  [say("録画", "Record"), ["deck", "rec"]],
  [say("トラッキング −", "Tracking −"), ["deck", "track_down"]],
  [say("トラッキング +", "Tracking +"), ["deck", "track_up"]],
  [say("表示の切り替え", "Display"), ["deck", "display"]],
  [say("カウンタを 0 に", "Counter reset"), ["deck", "reset"]],
  [say("取り出し", "Eject"), ["deck", "eject"]],
];

export class Remote {
  /** 上面が +Y、先端が -Z */
  readonly group: THREE.Group;
  held = false;
  private grasp = new Grasp();
  private rest = new THREE.Vector3();
  private restTurn = new THREE.Quaternion();
  private keys: { part: THREE.Object3D; y: number; press: number; want: number; again: number; send: (() => void) | null }[] = [];
  private led: THREE.MeshStandardMaterial;
  private flash = 0;

  constructor(link: Link, at: THREE.Vector3, sfx: (at: THREE.Vector3, down: boolean) => void, onBody: () => void, grain: Grain) {
    const model = models.remote;
    this.group = model.group;
    model.grain("shell", grain, 1);
    this.rest.copy(at).y += HALF;
    this.restTurn.setFromEuler(new THREE.Euler(0, -0.32, 0));
    this.group.position.copy(this.rest);
    this.group.quaternion.copy(this.restTurn);
    this.led = new THREE.MeshStandardMaterial({ color: "#300", emissive: "#ff2412", emissiveIntensity: 0 });
    model.dress("led", this.led);

    for (const [name, [to, id]] of KEYS) {
      const b = model.part(`key_${to}_${id}`);
      const send = () => {
        this.flash = 1;
        to === "deck" ? link.deck(id as DeckButton) : link.tv(id as TvButton);
      };
      const e = { part: b, y: b.position.y, press: 0, want: 0, again: 0, send: REPEATS.has(id) ? send : null };
      this.keys.push(e);
      const where = () => b.getWorldPosition(new THREE.Vector3());
      touchable(b, {
        hint: () => (this.held ? name : ""),
        off: () => !this.held,
        press: () => {
          e.want = 1;
          e.again = REPEAT_AFTER;
          sfx(where(), true);
          send();
        },
        release: () => {
          e.want = 0;
          sfx(where(), false);
        },
      });
    }
    touchable(this.group, { hint: () => (this.held ? say("リモコンを置く", "Put the remote down") : say("リモコン", "Remote control")), click: onBody });
  }

  /** `reach` は、持ったときに目に寄せる割合 */
  update(dt: number, camera: THREE.PerspectiveCamera, reach: number): void {
    const k = 1 - Math.exp(-dt / 0.07);
    if (this.held) {
      // 画面の右下。視野の広さに合わせて、端からはみ出さない位置に持つ
      const z = 4.5;
      const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2)) * z;
      const side = Math.min(half * camera.aspect - 0.42, half * 1.45);
      const turn = new THREE.Quaternion().setFromEuler(new THREE.Euler(Math.PI / 2 - 0.22, 0, 0.06, "ZXY"));
      this.grasp.hold(this.group, camera, new THREE.Vector3(side, -half + 1.08, -z), turn, k, reach);
    } else {
      this.grasp.drop();
      this.group.position.lerp(this.rest, k);
      this.group.quaternion.slerp(this.restTurn, k);
      this.group.scale.setScalar(THREE.MathUtils.lerp(this.group.scale.x, 1, k));
    }
    this.flash *= Math.exp(-dt / 0.12);
    this.led.emissiveIntensity = this.flash > 0.1 ? 3 : 0;
    for (const b of this.keys) {
      if (b.send && b.want && (b.again -= dt) <= 0) {
        b.again = REPEAT_EVERY;
        b.send();
      }
      b.press += (b.want - b.press) * (1 - Math.exp(-dt / 0.025));
      b.part.position.y = b.y - 0.022 * b.press;
    }
  }
}
