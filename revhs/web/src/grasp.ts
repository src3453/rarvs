// 手に持ったものの置き場所。
import * as THREE from "three";

/**
 * 目に寄せる割合。位置と大きさを目に向かって同じ割合で縮めるので、画面での見え方は変わらない。
 * 壁や台に近づいた視点でも、手に持ったものがめり込まない
 */
const REACH = 0.4;

export class Grasp {
  /** 目から見た位置と向き。カメラが動いても、手はついてくる */
  private at = new THREE.Vector3();
  private turn = new THREE.Quaternion();
  private on = false;

  /** 今ある場所から、目から見た `at` と `turn` へ寄せる */
  hold(g: THREE.Object3D, camera: THREE.Camera, at: THREE.Vector3, turn: THREE.Quaternion, k: number): void {
    if (!this.on) {
      this.on = true;
      camera.worldToLocal(this.at.copy(g.position));
      this.turn.copy(camera.quaternion).invert().multiply(g.quaternion);
    }
    this.at.lerp(at.multiplyScalar(REACH), k);
    this.turn.slerp(turn, k);
    camera.localToWorld(g.position.copy(this.at));
    g.quaternion.copy(camera.quaternion).multiply(this.turn);
    g.scale.setScalar(THREE.MathUtils.lerp(g.scale.x, REACH, k));
  }

  /** 手から離した。次は、そのときある場所から持ち直す */
  drop(): void {
    this.on = false;
  }
}
