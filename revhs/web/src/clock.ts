// 壁の掛け時計。ふだんは今の時刻を指し、針を回すと部屋の時刻がずれる。
import * as THREE from "three";
import { models } from "./model.ts";
import { PRINT, canvas } from "./textures.ts";

const DAY = 24 * 60;

/** 文字盤 */
function dial(): THREE.CanvasTexture {
  return canvas(1024, 1024, (g, w) => {
    g.fillStyle = "#f3f1ea";
    g.fillRect(0, 0, w, w);
    g.translate(w / 2, w / 2);
    g.fillStyle = "#1b1b1e";
    for (let i = 0; i < 60; i++) {
      const [wide, long] = i % 5 ? [4, 20] : [12, 38];
      g.save();
      g.rotate((i * Math.PI) / 30);
      g.fillRect(-wide / 2, -478, wide, long);
      g.restore();
    }
    g.font = `600 104px ${PRINT}`;
    g.textAlign = "center";
    g.textBaseline = "alphabetic";
    for (let i = 1; i <= 12; i++) {
      const a = (i * Math.PI) / 6;
      g.fillText(`${i}`, Math.sin(a) * 372, -Math.cos(a) * 372 + 37);
    }
  });
}

export class WallClock {
  readonly group = models.clock.group;
  /** 今の時刻に合わせるつまみ */
  readonly knob = models.clock.part("knob");
  private hands = { hour: models.clock.part("hour"), minute: models.clock.part("minute"), second: models.clock.part("second") };
  /** 今の時刻からのずれ [分] と、針が動いている途中のずれ */
  private shift = 0;
  private shown = 0;
  private press = 0;
  private knobY = this.knob.position.y;

  constructor() {
    models.clock.dress("face", new THREE.MeshStandardMaterial({ map: dial(), roughness: 0.8 }));
    // 小さなつまみは狙いにくいので、まわりごと触れるようにする
    const reach = new THREE.Mesh(new THREE.BoxGeometry(0.42, 0.26, 0.34), new THREE.MeshBasicMaterial({ visible: false }));
    reach.position.y = -0.04;
    this.knob.add(reach);
    this.update(0);
  }

  /** 部屋の時刻 [時]。0 以上 24 未満 */
  get hour(): number {
    const d = new Date(Date.now() + this.shown * 60000);
    return d.getHours() + d.getMinutes() / 60 + d.getSeconds() / 3600;
  }

  /** 合わせた先の時刻 */
  get text(): string {
    const d = new Date(Date.now() + Math.round(this.shift) * 60000);
    return `${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;
  }

  /** 時刻を進める・戻す [分] */
  turn(minutes: number): void {
    this.shift += minutes;
  }

  /** 今の時刻に戻す。何日ぶん回してあっても、近いほうへ半日までしか回さない */
  reset(): void {
    const days = Math.round(this.shift / DAY) * DAY;
    this.shown -= days;
    this.shift = 0;
    this.press = 1;
  }

  update(dt: number): void {
    // 秒針は回さないので、分針とそろうように、ずれは 1 分きざみにする
    const want = Math.round(this.shift);
    this.shown += (want - this.shown) * (1 - Math.exp(-dt / 0.16));
    if (Math.abs(want - this.shown) < 0.02) this.shown = want;
    this.press *= Math.exp(-dt / 0.12);
    this.knob.position.y = this.knobY + 0.05 * this.press;
    const hour = this.hour;
    this.hands.hour.rotation.z = (-hour * Math.PI) / 6;
    this.hands.minute.rotation.z = -hour * Math.PI * 2;
    this.hands.second.rotation.z = (-new Date().getSeconds() * Math.PI) / 30;
  }
}
