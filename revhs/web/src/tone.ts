// 部屋の光を、画面に出せる明るさに収める (トーンマッピング)。
// GT7 は、Polyphony Digital の「GT7 Tone Mapping」の見本のコード (MIT ライセンス) を、three.js のシェーダー (TSL) に移したもの。
//   https://blog.selfshadow.com/publications/s2025-shading-course/
//
// どの方式も、1 が SDR の白、`peak` が画面に出せるいちばん明るい光になるように返す。SDR なら `peak` は 1。
// GT7 はもともと HDR の画面にも対応している。Neutral は、明るいところを抑える曲線の行き先を `peak` に延ばした。
// ほかの方式は SDR の白で頭打ちになるので、白より明るい光だけを `peak` まで足している (独自の延ばし方)。
import type * as THREE from "three/webgpu";
import { Fn, acesFilmicToneMapping, agxToneMapping, exp, exp2, float, log2, max, min, mix, pow, reinhardToneMapping, select, smoothstep, vec3 } from "three/tsl";

export type Tone = "neutral" | "aces" | "agx" | "gt7" | "reinhard" | "none";
export const TONES: Tone[] = ["neutral", "aces", "agx", "gt7", "reinhard", "none"];

/**
 * 画面に SDR の白の 0.0017 倍の光を出すのに要る、トーンマッピングの前の明るさ。
 * 暗いところの沈み方は方式ごとに違うので、液晶の黒の浮きは、これを使って同じくらいに見せる
 */
export const FAINT: Record<Tone, number> = { neutral: 0.01633, aces: 0.0079, agx: 0.00493, gt7: 0.00482, reinhard: 0.00167, none: 0.00167 };

type Vec3 = THREE.Node<"vec3">;
type Float = THREE.Node<"float">;

const top = (c: Vec3) => max(c.r, max(c.g, c.b));
const rows = (c: Vec3, m: number[][]): Vec3 => vec3(c.dot(vec3(m[0][0], m[0][1], m[0][2])), c.dot(vec3(m[1][0], m[1][1], m[1][2])), c.dot(vec3(m[2][0], m[2][1], m[2][2])));

/** Khronos PBR Neutral。`peak` が 1 なら three.js の `neutralToneMapping` と同じ */
const neutral = (light: Vec3, peak: Float): Vec3 => {
  const low = min(light.r, min(light.g, light.b)).toConst();
  const c = light.sub(select(low.lessThan(0.08), low.sub(low.mul(low).mul(6.25)), float(0.04))).toConst();
  const start = 0.76, most = top(c).toConst(), room = peak.sub(start).toConst();
  const pressed = peak.sub(room.mul(room).div(most.add(room).sub(start))).toConst();
  const fade = float(1).sub(float(1).div(most.sub(pressed).mul(0.15).add(1)));
  return select(most.lessThan(start), c, mix(c.mul(pressed.div(most.max(1e-4))), vec3(pressed), fade));
};

/** SDR の白で頭打ちになる方式の結果 `shown` に、白より明るい光を足す */
const extend = (shown: Vec3, light: Vec3, peak: Float): Vec3 => {
  const room = peak.sub(1).toConst(), over = top(light).sub(0.8).max(0).toConst();
  const more = room.mul(exp(over.mul(over).div(over.add(0.4)).div(room.max(1e-3)).negate()).oneMinus());
  return shown.mul(more.add(1));
};

// ---- GT7 ----

/** 元のコードでの、SDR の白の明るさ。1 が 100 cd/m² で、白は 250 cd/m² */
const PAPER = 2.5;
const TO_2020 = [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0113], [0.0164, 0.088, 0.8956]];
const TO_709 = [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];
const TO_LMS = [[1688, 2146, 262], [683, 2951, 462], [99, 309, 3688]].map((r) => r.map((v) => v / 4096));
const FROM_LMS = [[3.43661, -2.50645, 0.0698454], [-0.79133, 1.9836, -0.192271], [-0.0259499, -0.0989137, 1.12486]];
const TO_ICTCP = [[2048, 2048, 0], [6610, -13613, 7003], [17933, -17390, -543]].map((r) => r.map((v) => v / 4096));
const FROM_ICTCP = [[1, 0.00860904, 0.11103], [1, -0.00860904, -0.11103], [1, 0.560031, -0.320627]];
/** ST 2084 (PQ) の定数 */
const M1 = 0.1593017578125, M2 = 78.84375, C1 = 0.8359375, C2 = 18.8515625, C3 = 18.6875;

const pq = (c: Vec3): Vec3 => {
  const y = pow(c.max(0).div(100), vec3(M1)).toConst();
  return exp2(log2(y.mul(C2).add(C1)).sub(log2(y.mul(C3).add(1))).mul(M2));
};
const unpq = (c: Vec3): Vec3 => {
  const n = pow(c.clamp(0, 1), vec3(1 / M2)).toConst();
  return pow(n.sub(C1).max(0).div(float(C2).sub(n.mul(C3))), vec3(1 / M1)).mul(100);
};
const ictcp = (c: Vec3): Vec3 => rows(pq(rows(c, TO_LMS)), TO_ICTCP);

const gt7 = (light: Vec3, peak: Float): Vec3 => {
  const MID = 0.538, LINEAR = 0.444, TOE = 1.28, K = (LINEAR - 1) / (0.25 - 1);
  const most = peak.mul(PAPER).toConst();
  const c = rows(light, TO_2020).max(0).mul(PAPER).toConst();
  const shoulder = most.mul(LINEAR + K).sub(most.mul(K * Math.exp(LINEAR / K)).mul(exp(c.div(most.mul(-K)))));
  const low = mix(pow(c.div(MID), vec3(TOE)).mul(MID), c, smoothstep(0, MID, c));
  // 成分ごとに曲線を掛けた色と、色の濃さを元の光に合わせた色を混ぜる
  const skewed = mix(shoulder, low, vec3(c.lessThan(most.mul(LINEAR)))).toConst();
  const seen = ictcp(c).toConst();
  const fade = smoothstep(0.98, 1.16, seen.x.div(ictcp(vec3(most)).x)).oneMinus();
  const scaled = rows(unpq(rows(vec3(ictcp(skewed).x, seen.yz.mul(fade)), FROM_ICTCP)), FROM_LMS).max(0);
  return rows(mix(skewed, scaled, 0.6).min(vec3(most)).div(PAPER), TO_709);
};

const none = (light: Vec3, peak: Float): Vec3 => light.min(vec3(peak));

/** `exposure` は映像全体の明るさ。光に掛けてから収めるので、明るくしても白は飛びにくい */
export const tonemap = (how: Tone, light: Vec3, exposure: Float, peak: Float): Vec3 =>
  Fn(() => {
    const c = light.mul(exposure).max(0).toConst();
    const sdr = { aces: acesFilmicToneMapping, agx: agxToneMapping, reinhard: reinhardToneMapping };
    const out = how === "neutral" ? neutral(c, peak) : how === "gt7" ? gt7(c, peak) : how === "none" ? none(c, peak) : extend(sdr[how](c, float(1)) as Vec3, c, peak);
    return out.clamp(0, peak);
  })();
