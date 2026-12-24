// 窓の外の光。時刻から、ブラインド越しに差す光と、部屋にまわる光を決める。
import * as THREE from "three";

export interface Daylight {
  /** ブラインド越しに差す光 (昼は日ざし、夜は月明かり) */
  beam: THREE.Color;
  strength: number;
  /** 空から部屋にまわる光 */
  sky: THREE.Color;
  fill: number;
}

/** 時刻、差す光の色と強さ、まわる光の色と強さ。季節は見ない。あいだはなめらかにつなぐ */
const HOURS: [number, string, number, string, number][] = [
  [0.0, "#7f9fc8", 1.1, "#8f9fb8", 0],
  [4.3, "#7f9fc8", 1.1, "#8f9fb8", 0],
  [5.2, "#8a94c8", 0.9, "#7f8fc0", 0.12],
  [6.0, "#ff9f78", 2.0, "#b0a0b8", 0.3],
  [7.5, "#ffd6a0", 4.2, "#c8ccd8", 0.6],
  [10.0, "#fff0d8", 6.0, "#d4e0f0", 0.9],
  [12.0, "#fff8ea", 6.6, "#dae6f4", 1.0],
  [15.0, "#ffe6bc", 5.6, "#d8dce4", 0.85],
  [16.8, "#ffb469", 4.4, "#d8b8a0", 0.6],
  [18.0, "#ff7038", 2.8, "#b88890", 0.34],
  [18.8, "#a06a98", 1.1, "#7c78a8", 0.14],
  [19.8, "#7f9fc8", 1.1, "#8f9fb8", 0],
  [24.0, "#7f9fc8", 1.1, "#8f9fb8", 0],
];
const KEYS = HOURS.map(([hour, beam, strength, sky, fill]) => ({ hour, beam: new THREE.Color(beam), strength, sky: new THREE.Color(sky), fill }));

/** `hour` は 0 以上 24 未満。結果を `to` に書く */
export function daylight(hour: number, to: Daylight): void {
  const i = KEYS.findIndex((k) => k.hour > hour);
  const a = KEYS[i - 1], b = KEYS[i];
  const t = THREE.MathUtils.smoothstep(hour, a.hour, b.hour);
  to.beam.lerpColors(a.beam, b.beam, t);
  to.strength = THREE.MathUtils.lerp(a.strength, b.strength, t);
  to.sky.lerpColors(a.sky, b.sky, t);
  to.fill = THREE.MathUtils.lerp(a.fill, b.fill, t);
}
