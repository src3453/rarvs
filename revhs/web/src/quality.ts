// 画質と、描画に使う API。操作ガイドで選び、ページを開き直して効かせる。
import * as THREE from "three/webgpu";
import { TONES, type Tone } from "./tone.ts";

export type Quality = "low" | "standard" | "high";
export type Engine = "webgpu" | "webgl";

const QUALITY = "revhs-quality";
const ENGINE = "revhs-engine";
const SETTINGS = "revhs-settings";

/** 輪郭のならし方 */
export type Smoothing = "none" | "fxaa" | "msaa";

/** 1 つずつ変えられる項目 */
export interface Settings {
  /** 描く細かさ。画面の画素の密度に対する割合 */
  scale: number;
  /** 描画が追いつかないとき、細かさを自動で下げる */
  adapt: boolean;
  /** 影の細かさ。0 なら影を落とさない */
  shadow: number;
  smoothing: Smoothing;
  bloom: boolean;
  /** 画面に見えているものの映り込み (SSR) */
  ssr: boolean;
  /** 映り込みを計算する細かさ。描く細かさに対する割合 */
  ssrScale: number;
  /** 物の隅や、接するところの陰り (SSAO) */
  ssao: boolean;
  /** 陰りを計算する細かさ。描く細かさに対する割合 */
  ssaoScale: number;
  /** モーションブラー */
  blur: boolean;
  /** 被写界深度。ピントの外れたものをぼかす */
  dof: boolean;
  /** トーンマッピングの方式 */
  tone: Tone;
  /** HDR の画面なら、SDR の白より明るい光も出す */
  hdr: boolean;
  /** HDR で出すいちばん明るい光。SDR の白に対する倍率 */
  peak: number;
  /** デッキ本体に、ビデオの信号を簡単な計算で済ませてもらう */
  light: boolean;
}

/**
 * CSS の 1 画素を、縦横それぞれ何画素で描くか。
 * MacBook の Retina のような密度 2 の画面をそのまま描くと GPU が追いつかないので、`most` で抑える
 */
const share = (most: number, scale = 1): number => Math.round((Math.min(devicePixelRatio, most) * scale * 100) / devicePixelRatio) / 100;

/** 光の扱い。画質にはよらない */
const TONE = { tone: "neutral", hdr: false, peak: 4 } as const;

export const PRESETS: Record<Quality, Settings> = {
  low: { scale: share(1, 0.67), adapt: true, shadow: 0, smoothing: "fxaa", bloom: false, ssr: false, ssrScale: 0.5, ssao: false, ssaoScale: 0.5, blur: false, dof: false, light: true, ...TONE },
  standard: { scale: share(1.25), adapt: true, shadow: 1024, smoothing: "msaa", bloom: true, ssr: false, ssrScale: 0.5, ssao: false, ssaoScale: 0.5, blur: false, dof: false, light: false, ...TONE },
  high: { scale: share(1.5), adapt: true, shadow: 2048, smoothing: "msaa", bloom: true, ssr: true, ssrScale: 0.5, ssao: true, ssaoScale: 0.5, blur: true, dof: true, light: false, ...TONE },
};

export const SCALE = { least: 0.25, most: 1 };
export const SHADOWS = [0, 512, 1024, 2048];
/** 映り込みと陰りの細かさ */
export const EFFECT_SCALES = [0.25, 0.5, 0.75, 1];
export const PEAKS = [2, 3, 4, 6, 8];
export const SMOOTHINGS: Smoothing[] = ["none", "fxaa", "msaa"];

const stored = localStorage.getItem(QUALITY);
export const quality: Quality = stored === "low" || stored === "high" ? stored : "standard";

/** `quality` から変えた項目。読めない値は捨てる */
function changes(): Partial<Settings> {
  let kept: Partial<Settings>;
  try {
    kept = JSON.parse(localStorage.getItem(SETTINGS) ?? "{}") ?? {};
  } catch {
    return {};
  }
  const isFlag = (v: unknown): boolean => typeof v === "boolean";
  const good: { [K in keyof Settings]: (v: unknown) => boolean } = {
    scale: (v) => typeof v === "number" && v >= SCALE.least && v <= SCALE.most,
    shadow: (v) => SHADOWS.includes(v as number),
    ssrScale: (v) => EFFECT_SCALES.includes(v as number),
    ssaoScale: (v) => EFFECT_SCALES.includes(v as number),
    smoothing: (v) => SMOOTHINGS.includes(v as Smoothing),
    tone: (v) => TONES.includes(v as Tone),
    peak: (v) => PEAKS.includes(v as number),
    hdr: isFlag, adapt: isFlag, bloom: isFlag, ssr: isFlag, ssao: isFlag, blur: isFlag, dof: isFlag, light: isFlag,
  };
  return Object.fromEntries(Object.entries(kept).filter(([k, v]) => good[k as keyof Settings]?.(v)));
}

const changed = changes();
export const settings: Settings = { ...PRESETS[quality], ...changed };
/** `quality` のとおりではなく、項目を変えてある */
export const custom = Object.keys(changed).length > 0;

/** WebGPU が使えるか。API があっても、GPU やドライバーが対応していないことがある */
export const webgpu: boolean = !!(await navigator.gpu?.requestAdapter().catch(() => null));
export const engine: Engine = webgpu && localStorage.getItem(ENGINE) !== "webgl" ? "webgpu" : "webgl";

/** いまウィンドウがある画面が HDR か */
export const hdrDisplay = matchMedia("(dynamic-range: high)");

function keep(key: string, value: string, usual: string): void {
  if (value === usual) localStorage.removeItem(key);
  else localStorage.setItem(key, value);
}

/** まとめて変える。1 つずつ変えた項目は忘れる */
export function chooseQuality(to: Quality): void {
  localStorage.removeItem(SETTINGS);
  keep(QUALITY, to, "standard");
  location.reload();
}

export function chooseEngine(to: Engine): void {
  keep(ENGINE, to, "webgpu");
  location.reload();
}

/** `quality` から変わった項目だけを覚える */
export function chooseSettings(to: Settings): void {
  const usual = PRESETS[quality];
  const differ = Object.entries(to).filter(([k, v]) => v !== usual[k as keyof Settings]);
  keep(SETTINGS, JSON.stringify(Object.fromEntries(differ)), "{}");
  location.reload();
}

export async function createRenderer(canvas: HTMLCanvasElement): Promise<THREE.WebGPURenderer> {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false, powerPreference: "high-performance", forceWebGL: engine === "webgl", ...(settings.hdr && engine === "webgpu" && { outputType: THREE.HalfFloatType }) });
  await renderer.init();
  renderer.shadowMap.enabled = settings.shadow > 0;
  renderer.shadowMap.type = THREE.PCFShadowMap;
  // トーンマッピングは `composer.ts` でまとめて掛ける
  renderer.toneMapping = THREE.NoToneMapping;
  return renderer;
}

/** 実際に動いている API。WebGPU を始められなければ、three.js が WebGL 2 に切り替える */
export const running = (renderer: THREE.WebGPURenderer): Engine => ("isWebGPUBackend" in renderer.backend ? "webgpu" : "webgl");
