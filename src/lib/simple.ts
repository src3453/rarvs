// かんたんモード (接続パッチベイ) の純関数。
// 接続の真理値表とつまみの式をここだけに置き、Svelte には依存しない。
// params は共有の $state を直接書き換える (モード固有のコピーは持たない)。

import { isDigitalFormat, retarget, type Connection, type Params, type Standard, type TapeFormat } from "./params.ts";

// ---- 接続 ----

export type TvSource = "camera" | "deck" | "antenna";
export type DeckSource = "camera" | "antenna";

/** パッチベイの接続。cable はテレビへの接続がデッキのときだけ意味を持つ */
export type Patch = { tvIn: TvSource; deckIn: DeckSource; cable: Connection; alt: boolean };

export type PortId = "camera.out" | "antenna.out" | "deck.out" | "deck.in" | "tv.in";

/** 出力ポート → 差せる入力ポート */
const LINKS: Record<string, readonly PortId[]> = {
  "camera.out": ["deck.in", "tv.in"],
  "antenna.out": ["deck.in", "tv.in"],
  "deck.out": ["tv.in"],
};

export function canConnect(from: PortId, to: PortId): boolean {
  return LINKS[from]?.includes(to) ?? false;
}

/** params から接続を読み直す (エンジン側の信号の流れに合わせた推論) */
export function readPatch(p: Params): Patch {
  const alt = p.muse.enabled || p.wvhs.enabled || p.dvd.enabled || p.ld.enabled || p.vcd.enabled;
  const rfAfter = p.rf.enabled && p.rf.placement !== "before_tape";
  return {
    tvIn: p.tape.enabled ? (rfAfter ? "antenna" : "deck") : rfAfter ? "antenna" : "camera",
    deckIn: p.rf.enabled && p.rf.placement !== "after_tape" ? "antenna" : "camera",
    cable: p.output.connection,
    alt,
  };
}

/** 代替経路 (MUSE / W-VHS / DVD / LD / VCD) を解除する */
export function disableAltPaths(p: Params): void {
  p.muse.enabled = false;
  p.wvhs.enabled = false;
  p.dvd.enabled = false;
  p.ld.enabled = false;
  p.vcd.enabled = false;
}

/**
 * 信号フラグだけを書く。camera.enabled・tape.format・output.connection・モデル系には触らない。
 * cable はユーザーがテレビのセレクトを変えたときだけ params.output.connection へ直接書く
 * (tvIn が deck でない間はエンジンが composite を使うため、値はそのまま保持して戻したときに復元する)。
 */
export function applyPatch(p: Params, patch: Patch): void {
  if (patch.alt) disableAltPaths(p);
  if (patch.tvIn === "deck") {
    p.tape.enabled = true;
    if (patch.deckIn === "antenna") {
      p.rf.enabled = true;
      p.rf.placement = "before_tape";
    } else {
      p.rf.enabled = false;
    }
  } else if (patch.tvIn === "antenna") {
    p.tape.enabled = false;
    p.rf.enabled = true;
    p.rf.placement = "after_tape";
  } else {
    p.tape.enabled = false;
    p.rf.enabled = false;
  }
  // アナログの受像機はコンポジット信号で受ける。DV / Digital8 の取り込み設定は壊さない
  if (!isDigitalFormat(p.tape.format)) p.encoder.enabled = true;
}

/** from → to を差し替える。差せない組み合わせなら false */
export function connect(p: Params, from: PortId, to: PortId): boolean {
  if (!canConnect(from, to)) return false;
  const next: Patch = { ...readPatch(p) };
  if (to === "deck.in") {
    next.tvIn = "deck";
    next.deckIn = from === "antenna.out" ? "antenna" : "camera";
  } else if (to === "tv.in") {
    next.tvIn = from === "deck.out" ? "deck" : from === "antenna.out" ? "antenna" : "camera";
  }
  applyPatch(p, next);
  return true;
}

export function isDeckUsed(p: Params): boolean {
  return p.tape.enabled || readPatch(p).tvIn === "deck";
}

export function isCameraUsed(p: Params): boolean {
  const patch = readPatch(p);
  return p.camera.enabled || patch.tvIn === "camera" || (p.tape.enabled && patch.deckIn === "camera");
}

export function isAntennaUsed(p: Params): boolean {
  const patch = readPatch(p);
  return patch.tvIn === "antenna" || (p.tape.enabled && patch.deckIn === "antenna");
}

// ---- つまみ (マクロ) ----

export type MacroId = "wear" | "noise" | "shake" | "fade" | "camera_age" | "rf_weak" | "receiver" | "audio" | "capture";
export type MacroValues = Record<MacroId, number>;

/** つまみの基準値 (既定値に方式とフォーマットを反映したもの)。params には書き戻さない */
export function macroBase(defaults: Params, p: Params): Params {
  return retarget(defaults, p.standard, p.tape.format, true);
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
    audio: c01((p.audio.hiss_db - b.audio.hiss_db) / 18),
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
      p.tape.dropout_rate = b.tape.dropout_rate + 0.03 * v2;
      p.tape.dropout_length = b.tape.dropout_length + 60 * v;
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
      // テープとアンプの音: ヒス・こもり・ワウ・フラッタ・ドロップアウト・ハム
      p.audio.hiss_db = b.audio.hiss_db + 18 * v;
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

/** 方式を変える (方式で変わる値だけ。既存の setControl と同じ) */
export function setStandard(snap: Params, standard: Standard): Params {
  return retarget(snap, standard, snap.tape.format, false);
}

// ---- かんたんモード用のプリセット ----
// 詳細モードのプリセットのうち、カメラ・デッキ・テレビ・アンテナ (+ 音声・取り込み) で完結するもの。
// 名前は params.ts の presets の名前そのもの (対訳も pPreset() で引き継ぐ)。
export const simplePresets: string[] = [
  // テープ系
  "VHS 標準 (SP)",
  "VHS 3倍 (EP)",
  "劣化したテープ",
  "TBC 付き S-VHS デッキ",
  // テープ系以外
  "放送受信 (テープなし)",
  "RF 接続のブラウン管",
  "撮像管カメラだけ (信号処理なし)",
  "家庭用ビジコンカメラ",
  "劣化した撮像管カメラ",
  "電波の弱い放送を録画",
  "DVD レコーダーでダビング",
  "2000年代の取り込み動画 (低ビットレート)",
  "転載を重ねたネット動画",
];
