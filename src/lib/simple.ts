// かんたんモード (接続ビュー) の純関数。
//
// エンジンの経路は 1 本だけで、区間はこの順に並ぶ (rarvs-ntsc pipeline.rs):
//
//   入力 (カメラ / ファイル) → [放送 RF: 録画前] → [テープ] → [放送 RF: デッキ→テレビ] → 受像機
//
// アンテナは映像の発生源ではなく、RF 区間 (変調・伝送・受信) を表す。映像を作るのは
// カメラ (camera.enabled) か入力ファイル/テストパターンだけ。放送とデッキは経路に入れたり外したりできる:
//   デッキ: tape.enabled
//   放送:   rf.enabled + rf.placement (before_tape / after_tape / both)

import { connection, isDigitalFormat, retarget, setTapeSpeed, type Params, type Standard, type TapeFormat, type TapeSpeed } from "./params.ts";

/** 経路上の信号 (ケーブルの色) */
export type Signal = "composite" | "s_video" | "component" | "direct" | "rf";

/** 放送 (RF) 区間の位置 */
export type RfStage = "before" | "after";

/** 放送を経路のどこに入れているか */
export function rfStages(p: Params): { before: boolean; after: boolean } {
  return {
    before: p.rf.enabled && p.rf.placement !== "after_tape",
    after: p.rf.enabled && p.rf.placement !== "before_tape",
  };
}

/** 放送区間を入れる/外す */
export function setRfStage(p: Params, stage: RfStage, on: boolean): void {
  const stages = rfStages(p);
  if (stage === "before") stages.before = on;
  else stages.after = on;
  p.rf.enabled = stages.before || stages.after;
  p.rf.placement = stages.before && stages.after ? "both" : stages.after ? "after_tape" : "before_tape";
  // 放送に載せるにはコンポジット信号が要る (DV / Digital8 の取り込み設定は壊さない)
  if (on && !isDigitalFormat(p.tape.format)) p.encoder.enabled = true;
}

/** デッキを経路に入れる/外す */
export function setTape(p: Params, on: boolean): void {
  p.tape.enabled = on;
  if (on && !isDigitalFormat(p.tape.format)) p.encoder.enabled = true;
}

/** 代替経路 (MUSE / W-VHS / DVD / LD / CED / VCD) を解除する */
export function disableAltPaths(p: Params): void {
  p.muse.enabled = false;
  p.wvhs.enabled = false;
  p.dvd.enabled = false;
  p.ld.enabled = false;
  p.ced.enabled = false;
  p.vcd.enabled = false;
}

/** 代替経路をやめて、入力 → デッキ → テレビ のシンプルな経路にする */
export function useSimplePath(p: Params): void {
  disableAltPaths(p);
  p.rf.enabled = false;
  p.tape.enabled = true;
  if (!isDigitalFormat(p.tape.format)) p.encoder.enabled = true;
}

/**
 * 4 本の接続 (入力→放送, 放送→デッキ, デッキ→放送, 放送→テレビ) の信号。
 * 区間の信号はエンジンと同じ順で決まる: 放送を通れば RF、受像機へは選んだ接続種別
 * (テープを通さなければ、入力からテレビまで 1 本のケーブル)。
 */
export function chainSignals(p: Params): [Signal, Signal, Signal, Signal] {
  const stages = rfStages(p);
  const base: Signal = p.tape.enabled ? "composite" : connection(p);
  const intoTape: Signal = stages.before ? "rf" : base;
  const outOfTape: Signal = p.tape.enabled ? connection(p) : intoTape;
  return [base, intoTape, outOfTape, stages.after ? "rf" : outOfTape];
}

/** 経路に入っている機器 (モジュールを出す条件) */
export function isDeckUsed(p: Params): boolean {
  return p.tape.enabled;
}

export function isCameraUsed(p: Params): boolean {
  return p.camera.enabled;
}

export function isAntennaUsed(p: Params): boolean {
  return p.rf.enabled;
}

// ---- つまみ (マクロ) ----

export type MacroId = "wear" | "noise" | "shake" | "fade" | "camera_age" | "rf_weak" | "receiver" | "audio" | "capture";
export type MacroValues = Record<MacroId, number>;

/** つまみの基準値 (既定値に方式・フォーマット・テープ速度を反映したもの)。params には書き戻さない */
export function macroBase(defaults: Params, p: Params): Params {
  return setTapeSpeed(retarget(defaults, p.standard, p.tape.format, true), p.deck.tape_speed);
}

const c01 = (x: number) => Math.min(1, Math.max(0, x)) * 100;
const safe = (v: number) => Math.max(1e-6, v);

/** つまみの位置を params の代表値から逆算する (詳細モードで代表値を変えると追従する) */
export function macroValues(p: Params, b: Params): MacroValues {
  return {
    wear: c01((1 - p.tape.luma_bw_mhz / safe(b.tape.luma_bw_mhz)) / 0.45),
    noise: c01(
      Math.max((p.tape.luma_noise_ire - b.tape.luma_noise_ire) / 8, (p.tape.fm_noise - b.tape.fm_noise) / 0.15),
    ),
    shake: c01((p.transport.jitter_samples - b.transport.jitter_samples) / 2.6),
    fade: c01((1 - p.encoder.chroma_gain / safe(b.encoder.chroma_gain)) / 0.4),
    camera_age: c01((p.camera.aging - b.camera.aging) / 0.8),
    rf_weak: c01((p.rf.snow_ire - b.rf.snow_ire) / 9),
    receiver: c01((1 - p.decoder.chroma_bw_mhz / safe(b.decoder.chroma_bw_mhz)) / 0.8),
    audio: c01(
      Math.max(p.audio.hiss_db - b.audio.hiss_db, p.audio.hifi_rf_noise_db - b.audio.hifi_rf_noise_db) / 18,
    ),
    capture: c01((1 - p.capture.bitrate_kbps / safe(b.capture.bitrate_kbps)) / 0.85),
  };
}

/**
 * つまみを動かしたときだけ、そのつまみの全ターゲットを基準値からの絶対値で書く。
 * モデル系 (luma_model / magnetic_model / ja_*) と tbc.* は変更しない。
 */
export function applyMacro(p: Params, b: Params, id: MacroId, value: number): void {
  const v = Math.min(100, Math.max(0, value)) / 100;
  const v2 = v * v;
  switch (id) {
    case "wear":
      p.tape.luma_bw_mhz = b.tape.luma_bw_mhz * (1 - 0.45 * v);
      p.tape.chroma_bw_khz = b.tape.chroma_bw_khz * (1 - 0.5 * v);
      p.tape.fm_channel_mhz = b.tape.fm_channel_mhz * (1 - 0.3 * v);
      // 増やす量は 発生率 × 長さ で決める (基準の長さが方式で違っても、欠ける量は同じだけ増える)
      p.tape.dropout_rate = b.tape.dropout_rate + (2.5 / Math.max(1, b.tape.dropout_length)) * v2;
      p.tape.dropout_length = b.tape.dropout_length * (1 + 0.75 * v);
      p.tape.crease_rate = b.tape.crease_rate + 2 * v2;
      p.tape.head_clog_rate = b.tape.head_clog_rate + 0.5 * v2;
      break;
    case "noise":
      p.tape.luma_noise_ire = b.tape.luma_noise_ire + 8 * v;
      p.tape.fm_noise = b.tape.fm_noise + 0.15 * v;
      p.tape.chroma_noise_ire = b.tape.chroma_noise_ire + 4 * v;
      p.tape.chroma_phase_noise_deg = b.tape.chroma_phase_noise_deg + 9 * v;
      p.signal.vertical_sync.noise_ire = b.signal.vertical_sync.noise_ire + 6 * v;
      p.signal.horizontal_sync.noise_ire = b.signal.horizontal_sync.noise_ire + 6 * v;
      p.signal.color_burst.noise_ire = b.signal.color_burst.noise_ire + 4 * v;
      p.signal.chroma_subcarrier.noise_ire = b.signal.chroma_subcarrier.noise_ire + 6 * v;
      break;
    case "shake":
      p.transport.jitter_samples = b.transport.jitter_samples + 2.6 * v;
      p.transport.wow_samples = b.transport.wow_samples + 3 * v;
      p.transport.vertical_jitter = b.transport.vertical_jitter + 0.8 * v;
      p.transport.head_switch_offset = b.transport.head_switch_offset + 14 * v;
      p.transport.tracking_error = b.transport.tracking_error + 0.45 * v;
      p.transport.skew_samples = b.transport.skew_samples + 12 * v;
      break;
    case "fade":
      p.encoder.chroma_gain = b.encoder.chroma_gain * (1 - 0.4 * v);
      p.tape.color_under_level = b.tape.color_under_level * (1 - 0.7 * v);
      p.decoder.saturation = b.decoder.saturation * (1 - 0.25 * v);
      // tanh のときだけ効く (他のモデルでは保持値)
      p.tape.saturation_ire = b.tape.saturation_ire - 35 * v;
      break;
    case "camera_age":
      p.camera.aging = b.camera.aging + 0.8 * v;
      p.camera.blemishes = b.camera.blemishes + Math.round(25 * v);
      p.camera.registration_px = b.camera.registration_px + 2.1 * v;
      p.camera.mismatch = b.camera.mismatch + 0.4 * v;
      p.camera.noise_pct = b.camera.noise_pct + 2.2 * v;
      p.camera.burn_rate = b.camera.burn_rate + 0.18 * v;
      p.camera.capacitive_lag = b.camera.capacitive_lag + 0.27 * v;
      p.camera.resolution_px = b.camera.resolution_px + 0.5 * v;
      break;
    case "rf_weak":
      p.rf.agc_enabled = v > 0;
      p.rf.signal_db = b.rf.signal_db - 20 * v;
      p.rf.snow_ire = b.rf.snow_ire + 9 * v;
      p.rf.ghost_gain = b.rf.ghost_gain + 0.18 * v;
      p.rf.interference_ire = b.rf.interference_ire + 3 * v;
      p.rf.sound_beat = b.rf.sound_beat + 0.4 * v;
      break;
    case "receiver":
      // 古い受像機: 色差帯域が狭く、水平 AFC と色副搬送波 PLL が弱く、輪郭が甘く、同期が揺れる
      p.decoder.chroma_bw_mhz = b.decoder.chroma_bw_mhz * (1 - 0.8 * v);
      p.decoder.h_pll = b.decoder.h_pll * (1 - 0.9 * v);
      p.decoder.burst_pll = b.decoder.burst_pll * (1 - 0.95 * v);
      p.decoder.luma_shelf_db = b.decoder.luma_shelf_db - 6 * v;
      p.decoder.clocks.horizontal.jitter_ns = b.decoder.clocks.horizontal.jitter_ns + 120 * v;
      p.decoder.clocks.chroma.jitter_ns = b.decoder.clocks.chroma.jitter_ns + 20 * v;
      break;
    case "audio":
      // テープとアンプの音: ヒス・こもり・ワウ・フラッタ・ドロップアウト・ハム・温かみ
      p.audio.hiss_db = b.audio.hiss_db + 18 * v;
      p.audio.hifi_rf_noise_db = b.audio.hifi_rf_noise_db + 18 * v;
      p.audio.warmth = Math.min(1, b.audio.warmth + 0.4 * v);
      p.audio.high_cut_hz = b.audio.high_cut_hz * (1 - 0.7 * v);
      p.audio.wow_pct = b.audio.wow_pct + 0.5 * v;
      p.audio.flutter_pct = b.audio.flutter_pct + 0.3 * v;
      p.audio.dropout_rate = b.audio.dropout_rate + 0.2 * v;
      p.audio.hum_db = b.audio.hum_db + 60 * v;
      break;
    case "capture":
      // 取り込みと圧縮: ビットレート・GOP・動き探索・コマ落ち・ADC ビット数
      p.capture.bitrate_kbps = Math.max(200, b.capture.bitrate_kbps * (1 - 0.85 * v));
      p.capture.gop = Math.round(b.capture.gop + 30 * v);
      p.capture.motion_search = Math.round(b.capture.motion_search * (1 - 0.85 * v));
      p.capture.frame_drop_rate = b.capture.frame_drop_rate + 0.04 * v;
      p.capture.adc_bits = Math.round(b.capture.adc_bits - 4 * v);
      break;
  }
}

/** つまみが持つテープ側の 4 つ (フォーマットを変えたときに引き継ぐ) */
const TAPE_MACROS = ["wear", "noise", "shake", "fade"] as const;

/**
 * フォーマットを変える (既存のフォーマット動作で FM モデルなども合わせる)。
 * つまみの位置は変わらないよう、新しい基準値でテープの 4 つを焼き直す。
 */
export function setTapeFormat(snap: Params, defaults: Params, format: TapeFormat, values: MacroValues): Params {
  const next = retarget(snap, snap.standard, format, true);
  const b = macroBase(defaults, next);
  for (const id of TAPE_MACROS) applyMacro(next, b, id, values[id]);
  return next;
}

/** テープ速度で基準値が変わるつまみ */
const SPEED_MACROS = ["wear", "noise", "shake", "audio"] as const;

/** 録画時のテープ速度を変える。動かしてあるつまみは、位置が変わらないよう新しい基準値で焼き直す */
export function setSpeed(snap: Params, defaults: Params, speed: TapeSpeed, values: MacroValues): Params {
  const next = setTapeSpeed(snap, speed);
  const b = macroBase(defaults, next);
  for (const id of SPEED_MACROS) if (values[id] > 0) applyMacro(next, b, id, values[id]);
  return next;
}

/** 方式を変える (方式で変わる値だけ。既存の setControl と同じ) */
export function setStandard(snap: Params, standard: Standard): Params {
  return retarget(snap, standard, snap.tape.format, false);
}
