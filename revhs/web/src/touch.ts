// 手で触れるもの。3D の部品に付けておくと、その子を指したときに見つかる。
import type { Object3D } from "three";

export interface Touch {
  /** マウスの先に出す名前 */
  hint?: () => string;
  /** 押した・離したとき (ボタン) */
  press?: () => void;
  release?: () => void;
  /** 動かさずに押して離したとき */
  click?: () => void;
  /** 指したときに縁を光らせるもの。書かなければ、付けた部品そのもの */
  mark?: () => Object3D[];
  /** 今は触れない */
  off?: () => boolean;
}

const touches = new WeakMap<Object3D, Touch>();

export function touchable<T extends Object3D>(o: T, t: Touch): T {
  t.mark ??= () => [o];
  touches.set(o, t);
  return o;
}

export function touchOf(o: Object3D | null): Touch | null {
  for (let p = o; p; p = p.parent) {
    const t = touches.get(p);
    if (t && !t.off?.()) return t;
  }
  return null;
}
