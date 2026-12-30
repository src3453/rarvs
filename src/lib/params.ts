// rarvs-ntsc の Params と対応する型と、GUI 用のパラメータ定義。
// Rust 側 (crates/rarvs-ntsc/src/params.rs) を変更したらここも合わせる。

import type { EqBand } from "#lib/lumaEq.ts";
import { isFontFile, isKanjiRom, type OsdParams } from "#lib/osd.ts";

export type Standard = "ntsc" | "pal";
export type TapeFormat = "vhs" | "svhs" | "beta" | "super_beta" | "video8" | "hi8" | "hi8_xr" | "vhs_c" | "svhs_c" | "dv" | "digital8" | "betacam" | "betacam_sp" | "umatic" | "umatic_sp" | "type_c" | "custom";
/** DV 方式 (デジタル記録) のフォーマット */
type DigitalFormat = "dv" | "digital8";
export const isDigitalFormat = (f: TapeFormat): f is DigitalFormat => f === "dv" || f === "digital8";
/** 輝度と色差を別のトラックに記録するフォーマット */
export const isBetacamFormat = (f: TapeFormat) => f === "betacam" || f === "betacam_sp";
/** コンポジット信号をそのまま FM 記録するフォーマット (1 インチ Type C) */
export const isDirectCompositeFormat = (f: TapeFormat) => f === "type_c";

export type ClockParams = {
  offset_ppm: number;
  drift_ppm: number;
  drift_time_s: number;
  wow_ppm: number;
  wow_hz: number;
  flutter_ppm: number;
  flutter_hz: number;
  jitter_ns: number;
};

/** 再生機 → 受像機の接続 */
/** 帯 (レターボックス / ピラーボックス) の見た目 */
export type BarParams = {
  fill: "color" | "blur";
  /** #rrggbb */
  color: string;
  /** ここから下は、ぼかした映像 (fill = "blur") だけに効く */
  blur_pct: number;
  brightness: number;
  saturation: number;
  hue_deg: number;
  color_temp: number;
};

export type Connection = "composite" | "s_video" | "component" | "direct";

export type Params = {
  /** テレビ方式 */
  standard: Standard;
  /** NTSC を 1 ライン 228 周期の非標準ラインにする (CGA・Apple II などの出力) */
  ntsc_228: boolean;
  /** 入力映像の画質調整 (カメラの有無に関わらずすべての映像に掛かる) */
  input: {
    enabled: boolean;
    blur_px: number;
    sharpness: number;
    sharpness_radius_px: number;
    sharpness_vertical: number;
    sharpness_coring: number;
    sharpness_limit: number;
    brightness: number;
    contrast: number;
    gamma: number;
    saturation: number;
    hue_deg: number;
    color_temp: number;
    tint: number;
  };
  camera: {
    enabled: boolean;
    exposure_ev: number;
    crosstalk: number;
    flare: number;
    registration_px: number;
    shading: number;
    resolution_px: number;
    target_gamma: number;
    dark_current: number;
    photo_lag: number;
    photo_lag_fields: number;
    capacitive_lag: number;
    bias_light: number;
    beam_current: number;
    target_saturation: number;
    comet_release: number;
    act: boolean;
    act_level: number;
    hysteresis: number;
    hysteresis_fields: number;
    burn_rate: number;
    burn_recovery: number;
    burn_limit: number;
    blemishes: number;
    amp_drive: number;
    amp_asymmetry: number;
    noise_pct: number;
    mismatch: number;
    aging: number;
    aperture: number;
    knee: number;
    knee_slope: number;
    white_clip: number;
    camera_gamma: number;
  };
  encoder: { enabled: boolean; luma_bw_mhz: number; i_bw_mhz: number; q_bw_mhz: number; uv_bw_mhz: number; chroma_gain: number; burst_level_pct: number; setup: Setup; white_point: WhitePoint; gamma: number };
  signal: {
    vertical_sync: { jitter: number; attenuation_pct: number; noise_ire: number };
    horizontal_sync: { jitter: number; attenuation_pct: number; noise_ire: number };
    color_burst: { jitter: number; attenuation_pct: number; noise_ire: number };
    chroma_subcarrier: { jitter: number; attenuation_pct: number; noise_ire: number };
  };
  vbi: {
    enabled: boolean;
    closed_caption: boolean;
    caption_text: string;
    caption_mode: "pop_on" | "roll_up" | "paint_on";
    caption_channel: number;
    vitc: boolean;
    vits: boolean;
    teletext: boolean;
    teletext_system: "nabts" | "jtes";
    teletext_lines: number;
    jtes_program: number;
    jtes_header: string;
    jtes_pages: string;
    jtes_superimpose: boolean;
    wss: boolean;
  };
  tape: {
    enabled: boolean;
    format: TapeFormat;
    luma_model: "simple" | "fm";
    fm_sync_mhz: number;
    fm_white_mhz: number;
    fm_channel_mhz: number;
    fm_demod: "zero_cross" | "delay_line" | "hilbert" | "pll";
    fm_noise: number;
    writing_speed_mps: number;
    head_spacing_um: number;
    head_loss_um: number;
    color_under_khz: number;
    color_under_level: number;
    luma_bw_mhz: number;
    emphasis_db: number;
    emphasis_mhz: number;
    nonlinear_emphasis: "auto" | "on" | "off";
    white_clip_ire: number;
    bearding_threshold_ire: number;
    bearding_strength: number;
    luma_noise_ire: number;
    luma_noise_shape: "fm" | "flat";
    modulation_noise: number;
    sharpness_db: number;
    luma_eq: { enabled: boolean; bands: EqBand[] };
    chroma_bw_khz: number;
    chroma_noise_ire: number;
    chroma_phase_noise_deg: number;
    chroma_lock_error_hz: number;
    chroma_lock_lines: number;
    chroma_crosstalk: number;
    chroma_comb: boolean;
    chroma_delay_samples: number;
    magnetic_model: "linear" | "tanh" | "jiles_atherton";
    magnetic_media: MagneticMedia;
    ja_solver: "table" | "exact";
    ja_oversample: "x4" | "x8" | "x16";
    rf_drive_hc: number;
    saturation_ire: number;
    rf_saturation: number;
    dropout_rate: number;
    dropout_length: number;
    dropout_depth_um: number;
    doc_threshold_db: number;
    doc_delay_samples: number;
    doc_hold_samples: number;
    doc_max_lines: number;
    doc_noise_bars: boolean;
    doc_gray: boolean;
    doc_gray_ire: number;
    dropout_compensation: boolean;
    crease_rate: number;
    crease_fields: number;
    scratch_rate: number;
    scratch_fields: number;
    head_clog_rate: number;
  };
  betacam: {
    c_fm_low_mhz: number;
    c_fm_high_mhz: number;
    head_jitter_ns: number;
    track_skew_ns: number;
    gain_mismatch_pct: number;
    tbc: boolean;
    tbc_range_us: number;
    show_ctdm: boolean;
  };
  type_c: {
    tbc: boolean;
    tbc_range_us: number;
    velocity_comp: boolean;
    residual_ns: number;
    sync_head: boolean;
  };
  dv: {
    dct_248: boolean;
    bitrate_scale: number;
    error_rate: number;
    burst_rate: number;
    burst_length: number;
    noise_rate: number;
    noise_length: number;
    noise_density: number;
    ecc: boolean;
    ecc_miss: number;
    head_clog_rate: number;
    head_clog_frames: number;
    edge_loss: number;
    concealment: boolean;
  };
  transport: {
    jitter_samples: number;
    jitter_correlation: number;
    wow_samples: number;
    wow_hz: number;
    friction_diff: number;
    head_entry_samples: number;
    head_switch_lines: number;
    head_switch_offset: number;
    head_switch_alternate: number;
    head_switch_jitter: number;
    head_switch_noise: number;
    skew_samples: number;
    tracking_error: number;
    tracking_speed: number;
    vertical_jitter: number;
  };
  tbc: {
    enabled: boolean;
    window_samples: number;
    gate_samples: number;
    reacquire_lines: number;
    loop_gain: number;
    error_rate: number;
    residual_samples: number;
    bits: number;
    regenerate_sync: boolean;
  };
  /** 受像機までの AV ケーブルで乗るノイズ */
  cable: {
    enabled: boolean;
    noise_ire: number;
    hum_ire: number;
    mains_hz: number;
    interference_ire: number;
    interference_mhz: number;
    impulse_ire: number;
    impulse_rate: number;
  };
  rf: {
    enabled: boolean;
    placement: "before_tape" | "after_tape" | "both";
    snow_ire: number;
    ghost_delay_us: number;
    ghost_gain: number;
    interference_ire: number;
    interference_mhz: number;
    sound_beat: number;
    agc_enabled: boolean;
    agc_mode: "keyed" | "peak" | "average" | "manual";
    agc_time_ms: number;
    agc_range_db: number;
    agc_offset_db: number;
    signal_db: number;
    overload_db: number;
    flutter_db: number;
    flutter_hz: number;
  };
  decoder: {
    yc_separation: "notch" | "comb" | "comb_adaptive" | "adaptive2d" | "comb3d";
    motion_threshold_ire: number;
    motion_adaptive: boolean;
    motion_fallback: "comb" | "comb_adaptive" | "adaptive2d";
    frame_buffer_bits: number;
    chroma_bw_mhz: number;
    luma_shelf_db: number;
    luma_shelf_mhz: number;
    chroma_shelf_db: number;
    chroma_shelf_mhz: number;
    setup: Setup;
    white_point: WhitePoint;
    gamma: number;
    chroma_demod: "iq" | "iq_wide" | "ry_by" | "xz";
    narrow_bw_mhz: number;
    xz_x_axis_deg: number;
    xz_x_gain: number;
    xz_z_axis_deg: number;
    xz_z_gain: number;
    xz_cathode_k: number;
    acc: boolean;
    color_killer: boolean;
    color_killer_mode: "phase" | "amplitude";
    color_killer_threshold_ire: number;
    h_pll: number;
    burst_pll: number;
    clocks: { chroma: ClockParams; horizontal: ClockParams; vertical: ClockParams };
    pal_delay_line: boolean;
    ynr_strength: number;
    dnr_strength: number;
    dnr_motion_threshold_ire: number;
    nr_bits: number;
    contrast: number;
    brightness: number;
    saturation: number;
    hue_deg: number;
    v_hold_pct: number;
    v_sync_window: number;
    v_integrator_us: number;
    vertical_position: number;
    caption_display: boolean;
    caption_channel: number;
    caption_font: string;
    teletext_display: boolean;
    teletext_program: number;
    teletext_page: number;
    teletext_reveal: boolean;
    teletext_font: string;
  };
  capture: {
    enabled: boolean;
    levels: "correct" | "washed_out" | "crushed";
    chroma_subsampling: "444" | "422" | "420" | "411";
    codec: boolean;
    codec_type: "mpeg2" | "mjpeg" | "h264" | "vp9" | "av1";
    bitrate_kbps: number;
    gop: number;
    motion_search: number;
    rate_control: number;
    frame_drop_rate: number;
    adc_bits: number;
  };
  audio: {
    enabled: boolean;
    mode: "linear" | "hifi" | "digital";
    video_sync: boolean;
    rf_sync: boolean;
    low_cut_hz: number;
    high_cut_hz: number;
    tape_speed: number;
    head_gap_um: number;
    head_spacing_um: number;
    bias_level: number;
    hiss_db: number;
    hiss_color: "white" | "pink" | "brown";
    warmth: number;
    drive_db: number;
    wow_pct: number;
    flutter_pct: number;
    dropout_rate: number;
    hifi_buzz: number;
    hifi_rf_noise_db: number;
    hifi_preemphasis_us: number;
    hifi_deviation_khz: number;
    hifi_compand: number;
    hum_db: number;
    hum_hz: number;
    agc: number;
    sample_rate_hz: number;
    bits: number;
    mono: boolean;
    digital_adpcm: boolean;
    digital_adpcm_bits: number;
    digital_error_rate: number;
    digital_burst_ms: number;
    digital_frame_ms: number;
    digital_mute: number;
    digital_repeat: number;
    digital_noise: number;
    codec_kbps: number;
  };
  output: {
    deinterlace: "weave" | "bob" | "single_field" | "blend" | "motion_adaptive_blend" | "yadif" | "qtgmc";
    deinterlace_params: {
      weave_temporal_weight_pct: number;
      bob_blend_pct: number;
      single_field_parity: "even" | "odd";
      blend_strength_pct: number;
      motion_adaptive_threshold: number;
      motion_adaptive_blend_pct: number;
      yadif_motion_threshold: number;
      yadif_search_radius: number;
      yadif_temporal_weight_pct: number;
      qtgmc_block_size: number;
      qtgmc_search_radius: number;
      qtgmc_temporal_weight_pct: number;
      qtgmc_sharpness_pct: number;
    };
    connection: Connection;
    direct_sampling: "444" | "422";
    /** 最終画面の縦横比 (経路の縦横比 / 4:3 / 16:9) */
    screen_aspect: "native" | "four_three" | "sixteen_nine";
    /** 4:3 / 16:9 への変換方法 (引き伸ばし / 縦横比を保ってレターボックス / 切り落とし) */
    aspect_mode: "stretch" | "fit" | "crop";
    /** 変換で出る帯 */
    bars: BarParams;
  };
  osd: OsdParams;
  /** タイムコードの表示 (TCR.00:00:00;00) */
  timecode: {
    enabled: boolean;
    /** {tc} {hh} {mm} {ss} {ff} {sep} {frame} {field} {ld} {chapter} を置き換える。{hh:1} のように桁数を付けられる */
    format: string;
    /** NTSC をドロップフレームで数える。start とともに VITC と OSD の要素にも効く */
    drop_frame: boolean;
    /** 先頭のフレームの値 (01:00:00:00) */
    start: string;
    margin_x: number;
    margin_y: number;
    /** テープに録画する映像へ焼き込む */
    burn: boolean;
    position: "top_left" | "top" | "top_right" | "bottom_left" | "bottom" | "bottom_right";
    background: boolean;
  };
  /** 動画ファイルの早送り・巻き戻し・スチル */
  deck: {
    enabled: boolean;
    heads: "two" | "wide_two" | "four";
    tape_speed: "sp" | "lp" | "ep";
    search_speed: number;
    servo: "capstan" | "reel";
    tracking: number;
    pseudo_vsync: boolean;
    accel_ms: number;
    tracking_shift: number;
    auto_tracking: boolean;
    auto_tracking_s: number;
    blue_back: boolean;
    digital_still: "off" | "field" | "frame";
    still_bits: number;
  };
  /** ブラウン管 (RetroArch slang シェーダー)。GUI 側の専用パネルで操作する */
  crt: {
    enabled: boolean;
    /** .slangp のパス */
    preset: string;
    /** 録画・書き出しの高さ [px] (幅は 4:3) */
    height: number;
    /** シェーダーパラメータの上書き */
    params: Record<string, number>;
  };
  /** 静止画入力の配置・パン */
  image: {
    fit: "stretch" | "original" | "cover" | "contain" | "pixel";
    zoom: number;
    pan_x: number;
    pan_y: number;
    speed_x: number;
    speed_y: number;
    exposure_ev: number;
    /** ドットクロック同期の配置で右へずらすサンプル数 (0..3) */
    pixel_phase: number;
  };
  /** 映像入力 (カメラ・動画・ウィンドウ) の配置 */
  source: {
    fit: "stretch" | "contain" | "cover" | "original";
    /** 余白の帯 (静止画の余白にも使う) */
    bars: BarParams;
  };
  /** MUSE (アナログハイビジョン)。有効にすると VHS / NTSC の経路の代わりに通す */
  muse: {
    enabled: boolean;
    gpu: boolean;
    emphasis: boolean;
    motion_vectors: boolean;
    auto_motion_info: boolean;
    decoder_mode: "full" | "intra_field" | "inter_frame";
    motion_threshold_low: number;
    motion_threshold_high: number;
    noise: number;
    gain_error_pct: number;
    channel_filter: boolean;
    channel_mhz: number;
  };
  /** DVD-Video。有効にすると VHS / NTSC の経路の代わりに MPEG-2 / MPEG-1 の記録・再生とプレイヤー接続を通す */
  dvd: {
    enabled: boolean;
    /** 映像コーデック (mpeg1 は 352×240/288) */
    video: "mpeg2" | "mpeg1";
    /** ディスクの画面の縦横比 (16:9 はアナモルフィック記録) */
    aspect: "four_three" | "sixteen_nine";
    output: Connection;
    /** レート制御方法 (fixed_q は DVD-Video の規格外) */
    rate_mode: "bitrate" | "fixed_q";
    /** 固定 Q モードの量子化スケール (1..31) */
    q: number;
    bitrate_kbps: number;
    gop_frames: number;
    motion_search: number;
    /** アンカーフレーム間に挟む B フレームの枚数 */
    b_frames: number;
    /** フィールド単位の動き補償 (インターレース) */
    field_motion: boolean;
    rate_control: number;
    read_error_rate: number;
    scratch_rate: number;
    scratch_length: number;
    scratch_density: number;
    ecc: boolean;
    ecc_miss: number;
    concealment: boolean;
    dac_bits: number;
    chroma_interpolation: boolean;
    /** 画素処理 (RGB→YUV・プレイヤー出力・動き探索) を GPU で行う */
    gpu: boolean;
  };
  /** LaserDisc (LaserVision)。CAV/CLV の機構・ビデオ FM・VBI・ディスク欠陥 */
  ld: {
    enabled: boolean;
    disc: {
      disc_type: "cav" | "clv";
      size: "12_inch" | "8_inch";
      side: "side_1" | "side_2";
      track_pitch_um: number;
      linear_velocity_mps: number;
      start_picture: number;
      chapter: number;
      cx: boolean;
      audio_mode: "stereo" | "mono" | "bilingual" | "ch1_mono_dump";
      teletext: boolean;
      copy_permitted: boolean;
    };
    channel: {
      cnr_db: number;
      response_mhz: number;
      tbe_scale: number;
      tbc: boolean;
      tbc_window_us: number;
      doc: boolean;
      doc_threshold_db: number;
    };
    defects: {
      pinholes: number;
      dust: number;
      dust_size_um: number;
      scratches: number;
      scratch_length_mm: number;
      scratch_width_um: number;
      scratch_radial: number;
      rot_areas: number;
      rot_size_mm: number;
      rot_severity: number;
    };
  };
  /** RCA SelectaVision CED。溝・針・静電容量の読み取り・プレイヤー (docs/ced.md) */
  ced: {
    enabled: boolean;
    disc: { start_minutes: number; eccentricity_um: number; warp_mm: number; waviness_um: number };
    stylus: { tracking_force_mg: number; wear: number };
    channel: { cnr_db: number; signal_depth_nm: number; audio: "none" | "mono" | "stereo" };
    player: {
      arm_stretcher: boolean;
      color_pll: boolean;
      defect_correction: boolean;
      defect_threshold_db: number;
      nlac: boolean;
      groove_correction: boolean;
      coring_ire: number;
    };
    defects: { dust: number; dust_size_um: number; scratches: number; scratch_length_mm: number; scratch_width_um: number };
  };
  /** Video CD 2.0。有効にすると MPEG-1 System / CD-ROM XA の経路を通す */
  vcd: {
    enabled: boolean;
    bitrate_kbps: number;
    gop_frames: number;
    motion_search: number;
    b_frames: number;
    rate_control: number;
    concealment: boolean;
    disc: {
      read_error_rate: number;
      scratch_rate: number;
      scratch_length: number;
      scratch_density: number;
      error_correction: boolean;
      ecc_miss: number;
    };
  };
  /** W-VHS (家庭用ハイビジョン VTR) の HD モード。有効にすると VHS / NTSC の経路の代わりに通す */
  wvhs: {
    enabled: boolean;
    rec_temporal: boolean;
    play_temporal: boolean;
    noise: number;
    channel_mhz: number;
    gain_mismatch_pct: number;
    offset_mismatch: number;
    sub_rf: number;
    main_rf: number;
    wow_ns: number;
    jitter_ns: number;
    head_jitter_ns: number;
    skew_ns: number;
    dropouts_per_field: number;
    dropout_us: number;
    clog_rate: number;
    clog_fields: number;
    tbc: boolean;
    tbc_range_us: number;
    cal: boolean;
    doc: boolean;
    show_blanking: boolean;
  };
  /** 追加ダビング回数 (0 = 通常) */
  dubs: number;
  seed: number;
};

export type Control =
  | { kind: "range"; path: string; label: string; min: number; max: number; step: number; unit?: string }
  | { kind: "bool"; path: string; label: string }
  | { kind: "select"; path: string; label: string; options: { value: string; label: string }[] }
  /** presets: 一覧から選べる値。label は表示例 */
  | { kind: "text"; path: string; label: string; placeholder?: string; presets?: { value: string; label: string }[] }
  /** 色 (#rrggbb) */
  | { kind: "color"; path: string; label: string }
  | { kind: "markup"; path: string; label: string }
  /** `without`: 選べない内蔵の書体 */
  | { kind: "font"; path: string; label: string; without?: string }
  | { kind: "eq"; path: string; label: string };

export type Group = { title: string; note?: string; controls: Control[] };

const r = (path: string, label: string, min: number, max: number, step: number, unit?: string): Control => ({
  kind: "range", path, label, min, max, step, unit,
});
const b = (path: string, label: string): Control => ({ kind: "bool", path, label });

/** 帯 (レターボックス / ピラーボックス) の見た目 */
const bars = (path: string): Control[] => [
  {
    kind: "select", path: `${path}.fill`, label: "帯の塗り方",
    options: [
      { value: "color", label: "単色" },
      { value: "blur", label: "映像をぼかしたもの" },
    ],
  },
  { kind: "color", path: `${path}.color`, label: "帯の色" },
  r(`${path}.blur_pct`, "帯: ぼかしの強さ", 0.5, 10, 0.1, "%"),
  r(`${path}.brightness`, "帯: 明るさ", 0, 1.5, 0.01),
  r(`${path}.saturation`, "帯: 彩度", 0, 2, 0.01),
  r(`${path}.hue_deg`, "帯: 色相", -180, 180, 1, "°"),
  r(`${path}.color_temp`, "帯: 色温度 (青 ↔ 赤)", -1, 1, 0.01),
];

export const groups: Group[] = [
  {
    title: "テレビ方式",
    note: "方式を変えると画像サイズ (NTSC 754×480 / PAL 922×576) とフィールド周波数が変わる。録画中なら録画は止まる。",
    controls: [
      {
        kind: "select", path: "standard", label: "方式",
        options: [
          { value: "ntsc", label: "NTSC (525 / 59.94 Hz)" },
          { value: "pal", label: "PAL-B/G (625 / 50 Hz)" },
        ],
      },
      b("ntsc_228", "228 周期ライン (コンピュータ出力)"),
    ],
  },
  {
    title: "MUSE (ハイビジョン)",
    note: "有効にすると VHS / NTSC の経路 (カメラ・テープ・受像機・CRT など) の代わりに、MUSE (1125/60, 16:9) のエンコード → 伝送路 → デコードを通す。GPU なら 30 フレーム/s で回る。CPU では 1 フレームに 0.1 秒前後かかるので、プレビューはコマ落ちする (動画の書き出しは全フレームを処理する)。書き出し先を .u16 にすると MUSE 信号を museld の muse-16 形式で書き出す。",
    controls: [
      b("muse.enabled", "MUSE の経路を通す"),
      b("muse.gpu", "GPU で処理する"),
      b("muse.emphasis", "エンファシス (線形・非線形)"),
      b("muse.motion_vectors", "全体動きベクトルを推定して送る"),
      b("muse.auto_motion_info", "動き情報を自動で決める"),
      {
        kind: "select", path: "muse.decoder_mode", label: "デコーダ",
        options: [
          { value: "full", label: "フルスペック (静止部・動き部の適応混合)" },
          { value: "intra_field", label: "簡易型 (すべてフィールド内補間)" },
          { value: "inter_frame", label: "すべて静止部 (フレーム間補間)" },
        ],
      },
      r("muse.motion_threshold_low", "動き検出しきい値 (下限)", 0, 32, 0.5, "符号値"),
      r("muse.motion_threshold_high", "動き検出しきい値 (上限)", 0, 64, 0.5, "符号値"),
      r("muse.noise", "伝送路の雑音", 0, 20, 0.1, "符号値 rms"),
      r("muse.gain_error_pct", "伝送路の利得誤差", -30, 30, 0.5, "%"),
      b("muse.channel_filter", "伝送路の帯域制限を使う"),
      r("muse.channel_mhz", "伝送路の帯域", 0.5, 8.1, 0.1, "MHz"),
    ],
  },
  {
    title: "W-VHS (ハイビジョン VTR)",
    note: "有効にすると VHS / NTSC の経路の代わりに、W-VHS の HD モード (ハイビジョンを 2 トラックの TCI 信号で FM 記録) の記録 → テープ → 再生を通す。MUSE も有効なら、MUSE の受信画を W-VHS で録って再生する。CPU で 1 フレーム数十 ms。",
    controls: [
      b("wvhs.enabled", "W-VHS の経路を通す"),
      b("wvhs.rec_temporal", "記録: テンポラル・エンファシス"),
      b("wvhs.play_temporal", "再生: テンポラル・ディエンファシス"),
      r("wvhs.noise", "RF ノイズ", 0, 0.5, 0.005),
      r("wvhs.channel_mhz", "再生伝送路の帯域", 8, 15.5, 0.1, "MHz"),
      r("wvhs.sub_rf", "Sub トラックの RF レベル", 0, 1.5, 0.01),
      r("wvhs.main_rf", "Main トラックの RF レベル", 0, 1.5, 0.01),
      r("wvhs.gain_mismatch_pct", "トラック間の利得差", -20, 20, 0.5, "%"),
      r("wvhs.offset_mismatch", "トラック間のオフセット差", -10, 10, 0.1, "%"),
      r("wvhs.wow_ns", "ワウ", 0, 3000, 10, "ns"),
      r("wvhs.jitter_ns", "ジッタ (共通)", 0, 30, 0.5, "ns"),
      r("wvhs.head_jitter_ns", "ジッタ (ヘッドごと)", 0, 100, 1, "ns"),
      r("wvhs.skew_ns", "トラック間のスキュー", -500, 500, 5, "ns"),
      r("wvhs.dropouts_per_field", "ドロップアウト", 0, 50, 0.1, "個/フィールド"),
      r("wvhs.dropout_us", "ドロップアウトの長さ", 0.5, 100, 0.5, "µs"),
      r("wvhs.clog_rate", "ヘッド目詰まりの起きやすさ", 0, 0.2, 0.001, "/フィールド"),
      r("wvhs.clog_fields", "目詰まりの長さ", 1, 300, 1, "フィールド"),
      b("wvhs.tbc", "TBC (トラックごと)"),
      r("wvhs.tbc_range_us", "TBC の補正範囲", 0, 3, 0.05, "µs"),
      b("wvhs.cal", "CAL でトラック間のレベルを合わせる"),
      b("wvhs.doc", "ドロップアウト補償"),
      b("wvhs.show_blanking", "帰線の DATA ラインを画面の上端に 1 行で出す"),
    ],
  },
  {
    title: "DVD-Video",
    note:
      "有効にすると VHS / NTSC の経路の代わりに、入力映像を実際の MPEG-2 または MPEG-1 で符号化してディスクに書き、傷・読み取り誤りを経て復号し、" +
      "プレイヤーの出力 (コンポジット / S 映像 / コンポーネント / ダイレクト) を受像機へつなぐ。MUSE / W-VHS が有効なときはそちらが優先。" +
      "MPEG-1 を選ぶと 352×240/288 (DVD-Video の MPEG-1 モード) になり、ビットレートは 1.856 Mbps に制限される。" +
      "量子化スケールと符号量は下のステータスに q / kbit で出る。音声・VOB/IFO ナビゲーションは未実装。" +
      "B フレームとフィールド動き補償はコード順への並べ替えを含めて実際のビットストリームとして符号化される" +
      "(動き探索は B / フィールドとも CPU の並列探索)。",
    controls: [
      b("dvd.enabled", "DVD-Video の経路を通す"),
      {
        kind: "select", path: "dvd.aspect", label: "ディスクの画面比",
        options: [
          { value: "four_three", label: "4:3" },
          { value: "sixteen_nine", label: "16:9 (アナモルフィック)" },
        ],
      },
      {
        kind: "select", path: "dvd.video", label: "映像コーデック",
        options: [
          { value: "mpeg2", label: "MPEG-2 (720×480/576)" },
          { value: "mpeg1", label: "MPEG-1 (352×240/288)" },
        ],
      },
      {
        kind: "select", path: "dvd.output", label: "プレイヤーの映像出力",
        options: [
          { value: "composite", label: "コンポジット (映像端子)" },
          { value: "s_video", label: "S 映像 (Y/C 分離)" },
          { value: "component", label: "コンポーネント (Y, Pb, Pr)" },
          { value: "direct", label: "ダイレクト (HDMI)" },
        ],
      },
      {
        kind: "select", path: "dvd.rate_mode", label: "レート制御 (固定 Q は非標準)",
        options: [
          { value: "bitrate", label: "目標ビットレート (規格準拠)" },
          { value: "fixed_q", label: "固定 Q (非標準・Q 値を直接指定)" },
        ],
      },
      r("dvd.bitrate_kbps", "目標ビットレート", 200, 9800, 100, "kbps"),
      r("dvd.q", "量子化スケール Q", 1, 31, 1),
      r("dvd.gop_frames", "GOP 長", 1, 30, 1, "frame"),
      r("dvd.motion_search", "動き探索範囲", 0, 16, 1, "px"),
      r("dvd.b_frames", "B フレーム", 0, 3, 1, "枚"),
      b("dvd.field_motion", "フィールド動き補償 (インターレース)"),
      r("dvd.rate_control", "レート制御の追従", 0, 1, 0.01),
      r("dvd.read_error_rate", "読み取りエラー", 0, 100, 0.1, "回/s"),
      r("dvd.scratch_rate", "傷 (バースト誤り)", 0, 50, 0.1, "回/s"),
      r("dvd.scratch_length", "傷の長さ", 1, 2000, 1, "byte"),
      r("dvd.scratch_density", "傷の中の誤り率", 0, 1, 0.01),
      b("dvd.ecc", "誤り訂正 (ECC)"),
      r("dvd.ecc_miss", "誤りの見逃し", 0, 1, 0.01),
      b("dvd.concealment", "エラー修整 (前のフレームで埋める)"),
      r("dvd.dac_bits", "プレイヤー DAC のビット数", 4, 10, 1, "bit"),
      b("dvd.chroma_interpolation", "色差を補間してアップサンプル"),
      b("dvd.gpu", "画素処理を GPU で行う (読み戻し込み)"),
    ],
  },
  {
    title: "LaserDisc (LD)",
    note:
      "有効にすると VHS / NTSC の経路の代わりに、CAV/CLV のディスク機構 → ビデオ FM (8.1/7.1 MHz) → VBI の 24/40-bit コード → " +
      "受像機を通す。Disc Rot・ゴミ・傷はディスク座標上の固定欠陥として再現し、DOC / TBE / TBC を経て画に出る。" +
      "音声 (AFM/CX/EFM) は作らない。送信側は工場録音相当の既定値を使う。MUSE / W-VHS が有効なときはそちらが優先。",
    controls: [
      b("ld.enabled", "LaserDisc の経路を通す"),
      {
        kind: "select", path: "ld.disc.disc_type", label: "記録方式",
        options: [
          { value: "cav", label: "CAV (標準再生・1 フレーム = 1 回転)" },
          { value: "clv", label: "CLV (長時間再生・線速度一定)" },
        ],
      },
      {
        kind: "select", path: "ld.disc.size", label: "ディスク直径",
        options: [
          { value: "12_inch", label: "12 インチ (最大半径 145 mm)" },
          { value: "8_inch", label: "8 インチ (最大半径 96 mm)" },
        ],
      },
      {
        kind: "select", path: "ld.disc.side", label: "面 (ステータスコード)",
        options: [
          { value: "side_1", label: "第 1 面" },
          { value: "side_2", label: "第 2 面" },
        ],
      },
      r("ld.disc.track_pitch_um", "トラックピッチ", 1.4, 2.0, 0.01, "µm"),
      r("ld.disc.linear_velocity_mps", "CLV 線速度 (0 = 自動)", 0, 12, 0.05, "m/s"),
      r("ld.disc.start_picture", "CAV の最初のピクチャ番号", 1, 79999, 1),
      r("ld.disc.chapter", "チャプタ番号", 0, 79, 1),
      b("ld.disc.cx", "CX 方式 (ステータス DC/BA)"),
      {
        kind: "select", path: "ld.disc.audio_mode", label: "音声モード (ステータスのみ)",
        options: [
          { value: "stereo", label: "ステレオ" },
          { value: "mono", label: "モノラル" },
          { value: "bilingual", label: "二か国語" },
          { value: "ch1_mono_dump", label: "Ch1 モノラルダンプ" },
        ],
      },
      b("ld.disc.teletext", "文字放送 (ステータス X33)"),
      b("ld.disc.copy_permitted", "コピー許可 (ステータス X34)"),
      r("ld.channel.cnr_db", "RF 搬送波対雑音比", 10, 60, 0.5, "dB"),
      r("ld.channel.response_mhz", "再生低域の帯域 (0 = 自動)", 0, 6, 0.1, "MHz"),
      r("ld.channel.tbe_scale", "時間軸誤差の倍率", 0, 2, 0.01),
      b("ld.channel.tbc", "プレイヤーの TBC"),
      r("ld.channel.tbc_window_us", "TBC の補正範囲", 0, 30, 0.5, "µs"),
      b("ld.channel.doc", "ドロップアウト補償 (DOC)"),
      r("ld.channel.doc_threshold_db", "DOC の検出しきい値", 0, 40, 0.5, "dB"),
      r("ld.defects.pinholes", "ピンホール", 0, 5000, 10, "個/面"),
      r("ld.defects.dust", "ゴミ", 0, 5000, 10, "個/面"),
      r("ld.defects.dust_size_um", "ゴミの直径 (中央値)", 10, 3000, 10, "µm"),
      r("ld.defects.scratches", "傷", 0, 50, 1, "本/面"),
      r("ld.defects.scratch_length_mm", "傷の長さ", 1, 50, 0.5, "mm"),
      r("ld.defects.scratch_width_um", "傷の幅", 5, 200, 1, "µm"),
      r("ld.defects.scratch_radial", "傷の向き (円周 ↔ 半径)", 0, 1, 0.01),
      r("ld.defects.rot_areas", "Disc Rot の領域", 0, 8, 1, "箇所/面"),
      r("ld.defects.rot_size_mm", "Rot 領域の半径", 2, 30, 0.5, "mm"),
      r("ld.defects.rot_severity", "Rot の進行度", 0, 1, 0.01),
    ],
  },
  {
    title: "CED (SelectaVision)",
    note:
      "有効にすると VHS / NTSC の経路の代わりに、針で溝をなぞる静電容量方式のビデオディスク RCA SelectaVision を通す。450 rpm (PAL は 375 rpm) で 1 回転に 4 フレーム。溝の凹凸、針の接触と跳ね、静電容量、FM 復調、プレイヤーの補正回路を計算する。音声は作らない。MUSE / W-VHS / LaserDisc が有効なときはそちらが優先。",
    controls: [
      b("ced.enabled", "CED の経路を通す"),
      r("ced.disc.start_minutes", "再生の開始位置", 0, 60, 0.5, "分"),
      r("ced.disc.eccentricity_um", "芯ずれ", 0, 500, 5, "µm"),
      r("ced.disc.warp_mm", "反りの高さ", 0, 3, 0.05, "mm"),
      r("ced.disc.waviness_um", "表面のうねり", 0, 1, 0.01, "µm"),
      r("ced.stylus.tracking_force_mg", "針圧", 15, 150, 1, "mg"),
      r("ced.stylus.wear", "針の摩耗", 0, 1, 0.01),
      r("ced.channel.cnr_db", "搬送波対雑音比", 25, 60, 0.5, "dB"),
      r("ced.channel.signal_depth_nm", "信号の深さ", 30, 120, 1, "nm"),
      {
        kind: "select", path: "ced.channel.audio", label: "音声搬送波",
        options: [
          { value: "none", label: "なし" },
          { value: "mono", label: "モノラル (716 kHz)" },
          { value: "stereo", label: "ステレオ (716 / 905 kHz)" },
        ],
      },
      b("ced.player.arm_stretcher", "アームストレッチャー"),
      b("ced.player.color_pll", "色の位相の補正 (PLL)"),
      b("ced.player.defect_correction", "欠陥の置き換え"),
      r("ced.player.defect_threshold_db", "欠陥とみなす搬送波の低下", 3, 30, 0.5, "dB"),
      b("ced.player.nlac", "サウンドビートの打ち消し (NLAC)"),
      b("ced.player.groove_correction", "溝の戻りの補正"),
      r("ced.player.coring_ire", "輝度のノイズ低減 (コアリング)", 0, 8, 0.1, "IRE"),
      r("ced.defects.dust", "ゴミ", 0, 50000, 100, "個/面"),
      r("ced.defects.dust_size_um", "ゴミの直径 (平均)", 1.5, 40, 0.5, "µm"),
      r("ced.defects.scratches", "傷", 0, 100, 1, "本/面"),
      r("ced.defects.scratch_length_mm", "傷の長さ", 0.5, 50, 0.5, "mm"),
      r("ced.defects.scratch_width_um", "傷の幅", 1, 60, 1, "µm"),
    ],
  },
  {
    title: "Video CD (VCD 2.0)",
    note:
      "有効にすると VHS / NTSC の経路の代わりに、入力映像を MPEG-1 (352×240/288、1152 kbps) で符号化し、" +
      "MPEG-1 System のパック / PES に多重化して CD-ROM XA Mode 2 Form 2 の 2324 バイトセクターに載せ、" +
      "傷・読み取り誤りを経て復号する。出力はプレイヤーのダイレクト映像 (受像機のアナログ処理は通さない)。" +
      "DVD-Video / MUSE / W-VHS が有効なときはそちらが優先。音声は未実装 (MPEG-1 Layer II のフレームは透過できる)。" +
      "量子化スケールと符号量は下のステータスに q / kbit で出る。",
    controls: [
      b("vcd.enabled", "Video CD の経路を通す"),
      r("vcd.bitrate_kbps", "目標ビットレート", 400, 1856, 8, "kbps"),
      r("vcd.gop_frames", "GOP 長", 1, 30, 1, "frame"),
      r("vcd.motion_search", "動き探索範囲", 0, 16, 1, "px"),
      r("vcd.b_frames", "B フレーム", 0, 3, 1, "枚"),
      r("vcd.rate_control", "レート制御の追従", 0, 1, 0.01),
      b("vcd.concealment", "エラー修整 (前のフレームで埋める)"),
      r("vcd.disc.read_error_rate", "読み取りエラー", 0, 100, 0.1, "回/s"),
      r("vcd.disc.scratch_rate", "傷 (バースト誤り)", 0, 50, 0.1, "回/s"),
      r("vcd.disc.scratch_length", "傷の長さ", 1, 2000, 1, "byte"),
      r("vcd.disc.scratch_density", "傷の中の誤り率", 0, 1, 0.01),
      b("vcd.disc.error_correction", "誤り訂正 (CIRC / EDC)"),
      r("vcd.disc.ecc_miss", "誤りの見逃し", 0, 1, 0.01),
    ],
  },
  {
    title: "映像入力 (カメラ・動画)",
    note: "カメラ・動画ファイル・ウィンドウキャプチャを画面 (4:3 / 16:9) に合わせる方法。変えると開いている入力を開き直す。帯の設定は静止画の余白にも効く。",
    controls: [
      {
        kind: "select", path: "source.fit", label: "スケーリング方法",
        options: [
          { value: "stretch", label: "引き伸ばし (縦横比を無視)" },
          { value: "contain", label: "アスペクト比を保つ (余白は帯)" },
          { value: "cover", label: "切り落として画面を覆う (16:9 → 4:3 は左右)" },
          { value: "original", label: "オリジナルサイズ (画素数を維持)" },
        ],
      },
      ...bars("source.bars"),
    ],
  },
  {
    title: "画像入力 (静止画)",
    note: "画像ファイルを開いているときだけ効く。速さを 0 以外にすると端で折り返しながらパンし続ける。",
    controls: [
      {
        kind: "select", path: "image.fit", label: "配置",
        options: [
          { value: "stretch", label: "引き伸ばし (縦横比を無視)" },
          { value: "original", label: "オリジナルサイズ (画像の画素を維持)" },
          { value: "cover", label: "画面を覆う (はみ出しはパンで見る)" },
          { value: "contain", label: "画面に収める (余白は帯)" },
          { value: "pixel", label: "ドットクロック同期 (アーティファクトカラー)" },
        ],
      },
      r("image.zoom", "拡大", 1, 4, 0.01, "×"),
      r("image.pan_x", "横位置", -1, 1, 0.01),
      r("image.pan_y", "縦位置", -1, 1, 0.01),
      r("image.speed_x", "横パン速度", -1, 1, 0.005, "画面/s"),
      r("image.speed_y", "縦パン速度", -1, 1, 0.005, "画面/s"),
      r("image.exposure_ev", "HDR 露出", -8, 8, 0.1, "EV"),
      r("image.pixel_phase", "ドット位相", 0, 3, 1, "サンプル"),
    ],
  },
  {
    title: "入力の画質調整",
    note: "入力映像すべてに最初に掛かる (撮像管カメラ・テープより前)。昔のビデオカメラの甘いレンズ、強い輪郭強調のハロー、色の癖などを作る。",
    controls: [
      b("input.enabled", "画質調整を有効にする"),
      r("input.blur_px", "ぼけ (レンズ)", 0, 4, 0.05, "px"),
      r("input.sharpness", "シャープネス", -1, 4, 0.01),
      r("input.sharpness_radius_px", "輪郭強調の太さ", 0.3, 4, 0.05, "px"),
      r("input.sharpness_vertical", "強調の方向 (横のみ ↔ 縦横)", 0, 1, 0.01),
      r("input.sharpness_coring", "コアリング", 0, 0.1, 0.001),
      r("input.sharpness_limit", "強調の上限", 0, 0.5, 0.005),
      r("input.brightness", "明るさ", -0.5, 0.5, 0.005),
      r("input.contrast", "コントラスト", 0, 2, 0.01),
      r("input.gamma", "ガンマ", 0.3, 3, 0.01),
      r("input.saturation", "彩度", 0, 2, 0.01),
      r("input.hue_deg", "色相", -180, 180, 1, "°"),
      r("input.color_temp", "色温度 (青 ↔ 赤)", -1, 1, 0.01),
      r("input.tint", "色かぶり (緑 ↔ マゼンタ)", -1, 1, 0.01),
    ],
  },
  {
    title: "撮像管カメラ: 光学系",
    note: "入力映像を被写体とみなし、RGB 3 管式の撮像管カメラで撮影した映像にする (パイプラインの先頭)。",
    controls: [
      b("camera.enabled", "撮像管カメラを通す"),
      r("camera.exposure_ev", "露出 (アイリス)", -4, 4, 0.1, "EV"),
      r("camera.crosstalk", "プリズムの混色", 0, 0.3, 0.005),
      r("camera.flare", "フレア", 0, 0.2, 0.005),
      r("camera.registration_px", "レジストレーションずれ", 0, 6, 0.05, "px"),
      r("camera.shading", "シェーディング", 0, 0.5, 0.01),
      r("camera.resolution_px", "ぼけ (ビームスポット)", 0, 4, 0.05, "px"),
    ],
  },
  {
    title: "撮像管カメラ: ターゲット・ビーム",
    note: "ビジコン: γ≒0.65・残像大・焼き付きやすい。プランビコン: γ≒0.95・残像小。サチコン: γ≒1.0。",
    controls: [
      r("camera.target_gamma", "ターゲット γ", 0.4, 1.2, 0.01),
      r("camera.dark_current", "暗電流", 0, 0.1, 0.001),
      r("camera.capacitive_lag", "容量性残像", 0, 2, 0.01),
      r("camera.photo_lag", "光導電性残像", 0, 0.9, 0.01),
      r("camera.photo_lag_fields", "残像の時定数", 0.5, 60, 0.5, "field"),
      r("camera.bias_light", "バイアス光", 0, 0.2, 0.002),
      r("camera.beam_current", "ビーム電流", 0.5, 6, 0.05, "×白"),
      r("camera.target_saturation", "ターゲット飽和", 1, 40, 0.5, "×白"),
      r("camera.comet_release", "コメットテール読み出し率", 0.05, 1, 0.01),
      b("camera.act", "ACT (アンチコメットテール)"),
      r("camera.act_level", "ACT レベル", 0.5, 5, 0.05, "×白"),
      r("camera.hysteresis", "ヒステリシス幅", 0, 0.2, 0.002),
      r("camera.hysteresis_fields", "ヒステリシス緩和", 1, 300, 1, "field"),
      r("camera.burn_rate", "焼き付き速度", 0, 1, 0.005, "/s"),
      r("camera.burn_recovery", "焼き付き回復", 0, 0.5, 0.005, "/s"),
      r("camera.burn_limit", "焼き付き上限", 0, 0.95, 0.01),
      r("camera.blemishes", "しみ・きず", 0, 200, 1),
    ],
  },
  {
    title: "撮像管カメラ: 増幅・プロセス",
    controls: [
      r("camera.amp_drive", "プリアンプ非線形", 0, 3, 0.01),
      r("camera.amp_asymmetry", "正負の非対称", -1, 1, 0.01),
      r("camera.noise_pct", "プリアンプ雑音", 0, 10, 0.05, "%"),
      r("camera.mismatch", "RGB 管のばらつき", 0, 1, 0.01),
      r("camera.aging", "撮像管の劣化", 0, 1, 0.01),
      r("camera.aperture", "輪郭補償", 0, 2, 0.01),
      r("camera.knee", "ニー開始", 0.5, 1.2, 0.01),
      r("camera.knee_slope", "ニー傾き", 0, 1, 0.01),
      r("camera.white_clip", "ホワイトクリップ", 0.8, 1.5, 0.01),
      r("camera.camera_gamma", "ガンマ補正", 0.3, 1, 0.01),
    ],
  },
  {
    title: "OSD (画面表示)",
    note:
      "タグ: <color=色> <bg=色> <edge=色> <shadow=色> <size=1〜8> <width=倍率> <height=倍率> <spacing=字間> <leading=行間> <blink> は </名前> で閉じる。" +
      "<pos=X,Y> (NTSC 754×480 / PAL 922×576 座標) と <align=left|center|right> は単独。" +
      "色は #rgb / #rrggbb / #rrggbbaa / white, black, red, green, blue, yellow, cyan, magenta, gray, orange, none。" +
      "置換: {counter} {date} {time} {Y} {M} {D} {h} {m} {s} {MON} {h12} {ampm} {f}。" +
      "記号: ▶ ◀ ■ ● ▲ ▼ ⏸ ❚ █ °。\\< \\{ で記号そのもの。" +
      "タイムコードの書式: 上のタグと置換に加えて {tcr} (TCR。VITC を読めないときは T*R) {tc} (時:分:秒:フレーム) {hh} {mm} {ss} {ff} {sep} (フレームの前の ; か :) {frame} (通しのフレーム数) {field} (フィールド 1 / 2) {field:*} (スチルの第 2 フィールドだけ *)、\\n で改行。" +
      "数は {hh:1} でゼロ埋めなし、{frame:6} で 6 桁のゼロ埋め、{hh:_2} で空白埋め。" +
      "フォント・文字サイズ・不透明度・開始日時は OSD とタイムコードで共通。",
    controls: [
      b("osd.enabled", "OSD を表示"),
      {
        kind: "select", path: "osd.mode", label: "マークアップの合成先",
        options: [
          { value: "direct", label: "ダイレクト (処理なし)" },
          { value: "capture", label: "キャプチャ段のみ" },
          { value: "composite", label: "デッキ出力に重畳 (コンポジット)" },
          { value: "tape", label: "テープに焼き込み (録画済み)" },
        ],
      },
      { kind: "markup", path: "osd.markup", label: "表示内容" },
      b("timecode.enabled", "タイムコードを表示"),
      b("timecode.burn", "タイムコードをテープに焼き込む"),
      {
        kind: "text", path: "timecode.format", label: "タイムコードの書式", placeholder: "{tcr}.{tc}{field:*}",
        presets: [
          { value: "{tcr}.{tc}{field:*}", label: "TCR.01:02:03;04*" },
          { value: "{tcr} {tc}", label: "TCR 01:02:03;04" },
          { value: "{tc}", label: "01:02:03;04" },
          { value: "{hh}:{mm}:{ss}", label: "01:02:03" },
          { value: "{hh:1}:{mm}:{ss}", label: "1:02:03" },
          { value: "{hh:1}:{mm}:{ss}.{ff}", label: "1:02:03.04" },
          { value: "{tc}.{field}", label: "01:02:03;04.1" },
          { value: "F{frame:6}", label: "F111582" },
          { value: "{ld}", label: "LD: 43609 / 0:24:15.01" },
          { value: "CH{chapter} {ld}", label: "LD: CH44 43609" },
          { value: "{ld}  {tc}", label: "LD: 43609  00:24:15;02" },
        ],
      },
      b("timecode.drop_frame", "タイムコードをドロップフレームで数える"),
      { kind: "text", path: "timecode.start", label: "タイムコードの開始値", placeholder: "00:00:00:00" },
      {
        kind: "select", path: "timecode.position", label: "タイムコードの位置",
        options: [
          { value: "top_left", label: "左上" },
          { value: "top", label: "上" },
          { value: "top_right", label: "右上" },
          { value: "bottom_left", label: "左下" },
          { value: "bottom", label: "下" },
          { value: "bottom_right", label: "右下" },
        ],
      },
      r("timecode.margin_x", "タイムコードの横の余白", 0, 300, 1, "px"),
      r("timecode.margin_y", "タイムコードの縦の余白", 0, 220, 1, "px"),
      b("timecode.background", "タイムコードの背景を黒く塗る"),
      { kind: "font", path: "osd.font", label: "フォント" },
      r("osd.font_index", "TTC 内の番号", 0, 7, 1),
      r("osd.font_dots", "ドット数 (0=なめらか)", 0, 32, 1, "dot"),
      {
        kind: "select", path: "osd.smoothing", label: "角の補間",
        options: [
          { value: "none", label: "なし" },
          { value: "saa5050", label: "SAA5050" },
          { value: "epx", label: "EPX (Scale2x / 3x)" },
          { value: "mmpx", label: "MMPX" },
          { value: "omniscale", label: "OmniScale" },
        ],
      },
      r("osd.smoothing_scale", "補間の倍率", 2, 6, 1, "倍"),
      r("osd.scale", "文字サイズ", 1, 8, 1),
      r("osd.width", "文字の横の倍率", 0.25, 4, 0.05, "倍"),
      r("osd.height", "文字の縦の倍率", 0.25, 4, 0.05, "倍"),
      r("osd.letter_spacing", "字間", -8, 32, 0.5, "dot"),
      r("osd.line_spacing", "行間", -8, 32, 0.5, "dot"),
      r("osd.opacity", "不透明度", 0, 1, 0.01),
      { kind: "text", path: "osd.start_datetime", label: "開始日時", placeholder: "1995-08-12 14:30:00" },
    ],
  },
  {
    title: "テープ: フォーマット",
    note:
      "フォーマットを選ぶと搬送波周波数・低域変換周波数・帯域などをまとめて設定し、FM モデルに切り替える " +
      "(テレビ方式を変えたときも、その方式での値に合わせ直す)。",
    controls: [
      b("tape.enabled", "テープを通す"),
      {
        kind: "select", path: "tape.format", label: "フォーマット",
        options: [
          { value: "vhs", label: "VHS" },
          { value: "svhs", label: "S-VHS" },
          { value: "vhs_c", label: "VHS-C" },
          { value: "svhs_c", label: "S-VHS-C" },
          { value: "beta", label: "ベータ (β-II)" },
          { value: "super_beta", label: "SuperBeta" },
          { value: "video8", label: "Video8" },
          { value: "hi8", label: "Hi8" },
          { value: "hi8_xr", label: "Hi8 XR" },
          { value: "dv", label: "DV (MiniDV)" },
          { value: "digital8", label: "Digital8" },
          { value: "betacam", label: "ベータカム" },
          { value: "betacam_sp", label: "ベータカム SP" },
          { value: "umatic", label: "U マチック" },
          { value: "umatic_sp", label: "U マチック SP" },
          { value: "type_c", label: "1 インチ (Type C)" },
          { value: "custom", label: "カスタム" },
        ],
      },
      {
        kind: "select", path: "deck.tape_speed", label: "録画時のテープ速度",
        options: [
          { value: "sp", label: "標準 (SP)" },
          { value: "lp", label: "LP" },
          { value: "ep", label: "3 倍 (EP)" },
        ],
      },
      {
        kind: "select", path: "tape.luma_model", label: "輝度の FM モデル",
        options: [
          { value: "fm", label: "FM を計算 (変調・伝送路・復調)" },
          { value: "simple", label: "簡易 (加算ノイズ・確率的ベアディング)" },
        ],
      },
      r("tape.fm_sync_mhz", "シンクチップ周波数", 2, 8, 0.05, "MHz"),
      r("tape.fm_white_mhz", "ホワイトピーク周波数", 2.5, 12, 0.05, "MHz"),
      r("tape.fm_channel_mhz", "再生伝送路の帯域", 2.5, 20, 0.1, "MHz"),
      {
        kind: "select", path: "tape.fm_demod", label: "FM の検波方式",
        options: [
          { value: "zero_cross", label: "ゼロ交差 (周期計測)" },
          { value: "delay_line", label: "遅延線 (パルスカウント)" },
          { value: "hilbert", label: "ヒルベルト変換 (位相差)" },
          { value: "pll", label: "PLL" },
        ],
      },
      r("tape.fm_noise", "RF ノイズ", 0, 0.5, 0.0005),
      r("tape.writing_speed_mps", "ヘッドの書き込み速度", 2, 30, 0.01, "m/s"),
      r("tape.head_spacing_um", "ヘッドの汚れ (スペーシング)", 0, 1, 0.01, "µm"),
      r("tape.head_loss_um", "再生 EQ が補う損失", 0, 1, 0.01, "µm"),
      r("tape.color_under_khz", "低域変換周波数", 400, 1200, 1, "kHz"),
      r("tape.color_under_level", "低域変換の記録レベル", 0, 0.6, 0.01),
    ],
  },
  {
    title: "DV (MiniDV / Digital8)",
    note:
      "フォーマットが DV / Digital8 のとき、アナログのテープ処理の代わりに使う。25 Mbps・4:1:1 (PAL は 4:2:0) の " +
      "DCT 圧縮で、5 マクロブロックごとに符号量が一定なので、細かい絵柄の周りだけブロックノイズが出る。" +
      "「コンポジット信号を通す」をオフにすると FireWire 取り込み (デジタルのまま)、オンならデッキのアナログ出力。",
    controls: [
      r("dv.bitrate_scale", "符号量 (1 = 25 Mbps)", 0.1, 2, 0.01, "×"),
      b("dv.dct_248", "動きのあるブロックを 2-4-8 DCT"),
      r("dv.noise_rate", "バーストノイズ (データ化け)", 0, 60, 0.1, "回/s"),
      r("dv.noise_length", "バーストノイズの長さ", 1, 400, 1, "MB"),
      r("dv.noise_density", "区間内のバイト誤り率", 0, 0.5, 0.001),
      b("dv.ecc", "誤り訂正 (ECC)"),
      r("dv.ecc_miss", "誤りの見逃し", 0, 1, 0.01),
      b("dv.concealment", "エラー修整 (前のフレームで埋める)"),
      r("dv.error_rate", "ブロックの読み取りエラー", 0, 0.05, 0.0005),
      r("dv.burst_rate", "ドロップアウト (読めない区間)", 0, 30, 0.1, "回/s"),
      r("dv.burst_length", "ドロップアウトの長さ", 1, 27, 1, "×5 MB"),
      r("dv.head_clog_rate", "ヘッド目詰まり", 0, 30, 0.5, "回/分"),
      r("dv.head_clog_frames", "目詰まりの長さ", 1, 120, 1, "frame"),
      r("dv.edge_loss", "トラック端の読み取り不良", 0, 0.5, 0.005),
    ],
  },
  {
    title: "ベータカム (色差トラック)",
    note:
      "輝度と色差を 2 本のトラックに別々に FM 記録する放送用の方式。R-Y と B-Y は時間軸を 1/2 に圧縮し、1 ラインの前半と後半に" +
      "並べて 1 本のトラックに時分割多重で記録する (CTDM)。低域変換クロマではないので、色の帯域が広く、輝度へのモアレも出ない。" +
      "輝度トラックの搬送波・帯域・雑音・ドロップアウトは「テープ」の設定を使う。",
    controls: [
      r("betacam.c_fm_low_mhz", "色差の搬送波 (下端)", 2, 9, 0.05, "MHz"),
      r("betacam.c_fm_high_mhz", "色差の搬送波 (上端)", 2.5, 10, 0.05, "MHz"),
      b("betacam.tbc", "内蔵 TBC"),
      r("betacam.tbc_range_us", "TBC の補正範囲", 0, 20, 0.1, "µs"),
      r("betacam.head_jitter_ns", "ヘッドごとの揺れ", 0, 500, 1, "ns"),
      r("betacam.track_skew_ns", "輝度と色差のトラックのずれ", -2000, 2000, 10, "ns"),
      r("betacam.gain_mismatch_pct", "B-Y の利得の狂い", -50, 50, 1, "%"),
      b("betacam.show_ctdm", "色差トラックの波形を画面に出す"),
    ],
  },
  {
    title: "1 インチ (Type C)",
    note:
      "放送局の編集室で使われたオープンリールの VTR。コンポジット信号を Y/C に分けず、色の副搬送波ごと 1 本の搬送波で FM 記録する。" +
      "色の帯域が広く、細部もほぼそのまま残る。1 フィールドを 1 本のトラックに記録するので、画面の下端にヘッド切替は出ない。" +
      "時間軸のずれがそのまま色相のずれになるため、TBC を通すのが前提。搬送波・帯域・雑音・ドロップアウトは「テープ」の設定を使う。",
    controls: [
      b("type_c.tbc", "TBC"),
      r("type_c.tbc_range_us", "TBC の補正範囲", 0, 30, 0.1, "µs"),
      b("type_c.velocity_comp", "ベロシティ補正"),
      r("type_c.residual_ns", "TBC の後に残る揺れ", 0, 50, 0.1, "ns"),
      b("type_c.sync_head", "シンクヘッド (帰線区間も記録)"),
    ],
  },
  {
    title: "テープ: 輝度 (FM 記録)",
    controls: [
      r("tape.luma_bw_mhz", "輝度帯域", 0.5, 6, 0.05, "MHz"),
      r("tape.luma_noise_ire", "FM ノイズ", 0, 20, 0.1, "IRE"),
      {
        kind: "select", path: "tape.luma_noise_shape", label: "FM ノイズの形",
        options: [
          { value: "fm", label: "FM の復調 (実測に近い)" },
          { value: "flat", label: "平坦 (以前のモデル)" },
        ],
      },
      r("tape.modulation_noise", "変調雑音", 0, 5, 0.05),
      r("tape.emphasis_db", "エンファシス", 0, 20, 0.5, "dB"),
      r("tape.emphasis_mhz", "エンファシス周波数", 0.1, 3, 0.05, "MHz"),
      {
        kind: "select", path: "tape.nonlinear_emphasis", label: "非線形エンファシス",
        options: [
          { value: "auto", label: "自動 (VHS の EP・LP だけ)" },
          { value: "on", label: "入" },
          { value: "off", label: "切" },
        ],
      },
      r("tape.white_clip_ire", "ホワイトクリップ", 100, 250, 1, "IRE"),
      r("tape.bearding_threshold_ire", "ベアディング閾値", 100, 250, 1, "IRE"),
      r("tape.bearding_strength", "ベアディング強度", 0, 3, 0.05),
      r("tape.sharpness_db", "再生ピーキング", -12, 12, 0.5, "dB"),
      b("tape.luma_eq.enabled", "再生 EQ"),
      { kind: "eq", path: "tape.luma_eq.bands", label: "再生 EQ の特性" },
    ],
  },
  {
    title: "テープ: 色 (低域変換記録)",
    controls: [
      r("tape.chroma_bw_khz", "クロマ帯域", 100, 2500, 10, "kHz"),
      r("tape.chroma_noise_ire", "クロマノイズ", 0, 20, 0.1, "IRE"),
      r("tape.chroma_phase_noise_deg", "位相ノイズ", 0, 45, 0.5, "°"),
      r("tape.chroma_lock_error_hz", "色同期の周波数ずれ", -500, 500, 5, "Hz"),
      r("tape.chroma_lock_lines", "色同期の引き込み", 1, 120, 1, "ライン"),
      r("tape.chroma_crosstalk", "隣のトラックの色漏れ", 0, 3, 0.05),
      b("tape.chroma_comb", "デッキの色のくし形"),
      r("tape.chroma_delay_samples", "Y/C 遅延", -10, 20, 1, "smp"),
    ],
  },
  {
    title: "テープ: 磁性体",
    note: "Jiles–Atherton はテープの種類ごとに保磁力と角形比へ当てはめた係数で、記録磁界を保磁力 Hc の倍数で指定する。" +
      "FM 輝度 RF はラインごとに状態を持って解き (既定は 8 倍オーバーサンプリング)、色と音声はバイアス (色は FM 搬送波、音声は交流バイアス) を掛けた J-A から作った曲線を使う。" +
      "係数は公称の保磁力・角形比からの見積もりで、実際のテープを測った値ではない。",
    controls: [
      {
        kind: "select", path: "tape.magnetic_model", label: "磁性体モデル",
        options: [
          { value: "tanh", label: "tanh 飽和" },
          { value: "jiles_atherton", label: "Jiles–Atherton (ヒステリシス)" },
          { value: "linear", label: "線形" },
        ],
      },
      r("tape.saturation_ire", "色の飽和レベル", 5, 150, 1, "IRE"),
      r("tape.rf_saturation", "RF の飽和レベル", 0.2, 5, 0.05),
      {
        kind: "select", path: "tape.magnetic_media", label: "テープの種類",
        options: [
          { value: "cobalt", label: "コバルト酸化鉄 (VHS・ベータ)" },
          { value: "high_cobalt", label: "高保磁力コバルト (S-VHS)" },
          { value: "metal_particle", label: "メタル (8mm・Hi8)" },
          { value: "ferric_audio", label: "音声用酸化鉄 (論文の係数)" },
        ],
      },
      r("tape.rf_drive_hc", "FM の記録磁界", 0.3, 6, 0.05, "×Hc"),
      {
        kind: "select", path: "tape.ja_solver", label: "J-A の解き方",
        options: [
          { value: "table", label: "表引き (高速)" },
          { value: "exact", label: "厳密 (RK4)" },
        ],
      },
      {
        kind: "select", path: "tape.ja_oversample", label: "J-A のオーバーサンプリング",
        options: [
          { value: "x4", label: "4 倍 (高速)" },
          { value: "x8", label: "8 倍" },
          { value: "x16", label: "16 倍 (高精度)" },
        ],
      },
    ],
  },
  {
    title: "テープ: ドロップアウト",
    controls: [
      r("tape.dropout_rate", "発生率 (/ライン)", 0, 0.02, 0.00001),
      r("tape.dropout_length", "平均長", 1, 1500, 1, "smp"),
      r("tape.dropout_depth_um", "テープの浮き", 0, 3, 0.05, "µm"),
      b("tape.dropout_compensation", "ドロップアウト補償 (DOC)"),
      r("tape.doc_threshold_db", "DOC の検出レベル", 3, 40, 1, "dB"),
      r("tape.doc_delay_samples", "DOC の遅れ", 0, 60, 1, "smp"),
      r("tape.doc_hold_samples", "DOC の戻りの遅れ", 0, 120, 1, "smp"),
      r("tape.doc_max_lines", "DOC の上限", 0, 100, 1, "ライン"),
      b("tape.doc_noise_bars", "ノイズバーも補償"),
      b("tape.doc_gray", "長い欠落を灰色で埋める"),
      r("tape.doc_gray_ire", "灰色の明るさ", 0, 100, 1, "IRE"),
    ],
  },
  {
    title: "テープ: 傷み",
    note: "しわは画面を流れる帯状のノイズ、縦傷は同じ高さに出続ける短い横筋、目詰まりは画面全体が一瞬砂嵐になる。",
    controls: [
      r("tape.crease_rate", "しわ (回/分)", 0, 30, 0.5),
      r("tape.crease_fields", "しわの長さ", 2, 120, 1, "field"),
      r("tape.scratch_rate", "縦傷 (回/分)", 0, 60, 0.5),
      r("tape.scratch_fields", "縦傷の長さ", 2, 1200, 1, "field"),
      r("tape.head_clog_rate", "ヘッド目詰まり (回/分)", 0, 30, 0.5),
    ],
  },
  {
    title: "ダビング (多重コピー)",
    note: "再生したコンポジット信号をデコードせず、そのまま次のデッキで録画・再生する。同期信号やバーストの劣化・時間軸の揺れが世代ごとに積み重なる (テープ・TBC を回数ぶん通す。処理は回数に比例して重くなる)。",
    controls: [
      r("dubs", "追加ダビング回数", 0, 15, 1, "回"),
    ],
  },
  {
    title: "走行系・ヘッド",
    controls: [
      r("transport.jitter_samples", "時間軸ジッタ", 0, 5, 0.05, "smp"),
      r("transport.jitter_correlation", "ジッタ相関", 0, 0.999, 0.001),
      r("transport.wow_samples", "ワウフラッタ", 0, 20, 0.1, "smp"),
      r("transport.wow_hz", "ワウ周波数", 0.1, 30, 0.1, "Hz"),
      r("transport.friction_diff", "録画時との摩擦の差", -0.3, 0.3, 0.005),
      r("transport.head_entry_samples", "走査の始まりのずれ", -40, 40, 0.5, "smp"),
      r("transport.head_switch_lines", "ヘッド切替の位置", 0, 30, 1, "line"),
      r("transport.head_switch_offset", "ヘッド切替ずれ", -80, 80, 0.5, "smp"),
      r("transport.head_switch_alternate", "ヘッド取付誤差", -40, 40, 0.5, "smp"),
      r("transport.head_switch_jitter", "切替ずれのばらつき", 0, 40, 0.5, "smp"),
      r("transport.head_switch_noise", "ヘッド切替ノイズ", 0, 3, 0.05),
      r("transport.skew_samples", "スキュー", -40, 40, 0.5, "smp"),
      r("transport.tracking_error", "トラッキングずれ", 0, 1, 0.01),
      r("transport.tracking_speed", "ノイズバー速度", -10, 10, 0.1, "line/f"),
      r("transport.vertical_jitter", "垂直揺れ", 0, 4, 0.05, "line"),
    ],
  },
  {
    title: "早送り・巻き戻し・スチル",
    note: "動画ファイルの再生バーで切り替える。テープの速さ・ヘッドの軌跡・サーボの動きから、ノイズバーの本数と位置、停止時の画を計算する。プレビューと録画に効き、動画の書き出しには掛からない。",
    controls: [
      b("deck.enabled", "テープの走行を再現する"),
      {
        kind: "select", path: "deck.heads", label: "ビデオヘッド",
        options: [
          { value: "two", label: "標準 2 ヘッド" },
          { value: "wide_two", label: "幅広 2 ヘッド" },
          { value: "four", label: "4 ヘッド" },
        ],
      },
      {
        kind: "select", path: "deck.digital_still", label: "デジタルスチル",
        options: [
          { value: "off", label: "なし (テープを読み続ける)" },
          { value: "field", label: "フィールドスチル" },
          { value: "frame", label: "フレームスチル" },
        ],
      },
      r("deck.still_bits", "スチルメモリのビット数 (0 = なし)", 0, 10, 1, "bit"),
      r("deck.search_speed", "サーチ速度", 2, 21, 1, "倍"),
      {
        kind: "select", path: "deck.servo", label: "サーチ中のテープ駆動",
        options: [
          { value: "capstan", label: "キャプスタン (位相を合わせる)" },
          { value: "reel", label: "リール (速さだけ合わせる)" },
        ],
      },
      r("deck.tracking", "トラッキング調整", -1, 1, 0.01, "トラック"),
      r("deck.tracking_shift", "読み込み・早送り後のトラッキングずれ", 0, 1, 0.01, "トラック"),
      b("deck.auto_tracking", "オートトラッキング"),
      r("deck.auto_tracking_s", "自動補正にかかる時間", 1, 15, 0.5, "秒"),
      b("deck.pseudo_vsync", "擬似垂直同期を差し込む"),
      r("deck.accel_ms", "加速にかかる時間", 50, 1500, 10, "ms"),
      b("deck.blue_back", "停止中は青一色にする"),
    ],
  },
  {
    title: "TBC (タイムベースコレクタ)",
    note: "再生信号をラインメモリに取り込み、同期を検出して時間軸の揺れを取り除く。同期を見失う・誤検出するとラインが横に飛ぶ (TBC エラー)。",
    controls: [
      b("tbc.enabled", "TBC を通す"),
      r("tbc.window_samples", "補正範囲", 0, 80, 0.5, "smp"),
      r("tbc.gate_samples", "同期ゲート幅", 0.5, 40, 0.5, "smp"),
      r("tbc.reacquire_lines", "再捕捉までのライン数", 0, 30, 1, "line"),
      r("tbc.loop_gain", "同期への追従", 0.05, 1, 0.01),
      r("tbc.error_rate", "同期の誤検出", 0, 0.05, 0.0005),
      r("tbc.residual_samples", "残留ジッタ", 0, 1, 0.01, "smp"),
      r("tbc.bits", "A/D ビット数 (0 = なし)", 0, 12, 1, "bit"),
      b("tbc.regenerate_sync", "同期を作り直す"),
    ],
  },
  {
    title: "受像機への接続 (AV ケーブル)",
    note:
      "再生機から受像機までの接続。テープを通さないときは、カメラやゲーム機などの映像出力を直接つなぐ。" +
      "ノイズはアナログのケーブルにだけ乗り、RF 接続とダイレクトには乗らない。DVD・LaserDisc・CED のプレイヤーの出力にも乗る。",
    controls: [
      {
        kind: "select", path: "output.connection", label: "受像機への接続",
        options: [
          { value: "composite", label: "コンポジット (映像端子)" },
          { value: "s_video", label: "S 映像 (Y/C 分離)" },
          { value: "component", label: "コンポーネント (Y, Pb, Pr)" },
          { value: "direct", label: "ダイレクト (デジタル / HDMI)" },
        ],
      },
      {
        kind: "select", path: "output.direct_sampling", label: "ダイレクト: 色差の標本化",
        options: [
          { value: "444", label: "4:4:4" },
          { value: "422", label: "4:2:2" },
        ],
      },
      b("cable.enabled", "ケーブルのノイズ"),
      r("cable.noise_ire", "白色雑音", 0, 30, 0.1, "IRE"),
      r("cable.hum_ire", "電源ハム", 0, 15, 0.1, "IRE"),
      r("cable.mains_hz", "電源周波数", 45, 65, 0.01, "Hz"),
      r("cable.interference_ire", "妨害波", 0, 20, 0.1, "IRE"),
      r("cable.interference_mhz", "妨害波の周波数", 0.1, 6, 0.01, "MHz"),
      r("cable.impulse_ire", "パルスノイズ", 0, 100, 1, "IRE"),
      r("cable.impulse_rate", "パルスの頻度", 0, 2000, 1, "回/s"),
    ],
  },
  {
    title: "RF 接続 (アンテナ端子)",
    note: "チューナ経由で受けたときの劣化。放送受信 (録画前) / デッキ→テレビ (再生後) / 両方を選べる。",
    controls: [
      b("rf.enabled", "RF 経由で受像"),
      {
        kind: "select", path: "rf.placement", label: "経路",
        options: [
          { value: "after_tape", label: "デッキ → テレビ (テープの後)" },
          { value: "before_tape", label: "放送受信 → 録画 (テープの前)" },
          { value: "both", label: "両方 (放送を録画して RF で再生)" },
        ],
      },
      r("rf.snow_ire", "スノー", 0, 30, 0.1, "IRE"),
      r("rf.ghost_gain", "ゴースト", -0.6, 0.6, 0.01),
      r("rf.ghost_delay_us", "ゴースト遅延", 0.1, 10, 0.05, "µs"),
      r("rf.interference_ire", "ビート妨害", 0, 20, 0.1, "IRE"),
      r("rf.interference_mhz", "ビート周波数", 0.1, 4.5, 0.01, "MHz"),
      r("rf.sound_beat", "音声ビート", 0, 3, 0.01),
      b("rf.agc_enabled", "受信レベルと AGC を模擬"),
      {
        kind: "select", path: "rf.agc_mode", label: "AGC 方式",
        options: [
          { value: "keyed", label: "キード (同期先端)" },
          { value: "peak", label: "ピーク" },
          { value: "average", label: "平均値" },
          { value: "manual", label: "固定利得 (AGC なし)" },
        ],
      },
      r("rf.signal_db", "受信レベル", -50, 30, 0.5, "dB"),
      r("rf.agc_time_ms", "AGC 時定数", 0.1, 1000, 0.1, "ms"),
      r("rf.agc_range_db", "AGC 範囲", 0, 60, 1, "dB"),
      r("rf.agc_offset_db", "AGC 基準ずれ", -12, 12, 0.1, "dB"),
      r("rf.overload_db", "過入力レベル", 0, 30, 0.5, "dB"),
      r("rf.flutter_db", "フラッター", 0, 20, 0.1, "dB"),
      r("rf.flutter_hz", "フラッター周波数", 0.1, 30, 0.1, "Hz"),
    ],
  },
  {
    title: "エンコーダ (送出側)",
    note: "コンポジット信号を通さないと、カメラ・OSD・DV・キャプチャだけを通す (アナログのテープ・RF・TBC・受像機は飛ばす)。",
    controls: [
      b("encoder.enabled", "コンポジット信号 (NTSC / PAL) を通す"),
      r("encoder.luma_bw_mhz", "輝度帯域", 1, 6, 0.05, "MHz"),
      r("encoder.i_bw_mhz", "I 帯域", 0.2, 3, 0.05, "MHz"),
      r("encoder.q_bw_mhz", "Q 帯域", 0.1, 3, 0.05, "MHz"),
      r("encoder.uv_bw_mhz", "U/V 帯域 (PAL)", 0.2, 3, 0.05, "MHz"),
      r("encoder.chroma_gain", "色ゲイン", 0, 3, 0.01),
      r("encoder.burst_level_pct", "バースト振幅", 0, 300, 1, "%"),
      {
        kind: "select", path: "encoder.setup", label: "セットアップ (黒レベル)",
        options: [
          { value: "auto", label: "方式の標準 (NTSC 7.5 / PAL 0 IRE)" },
          { value: "ire7_5", label: "7.5 IRE (RS-170A / SMPTE 170M)" },
          { value: "ire0", label: "0 IRE (旧 NTSC-J)" },
        ],
      },
      {
        kind: "select", path: "encoder.white_point", label: "番組の基準白",
        options: [
          { value: "d65", label: "D65 (SMPTE 170M)" },
          { value: "d93", label: "D93 (9300 K + 27 MPCD・日本)" },
        ],
      },
      r("encoder.gamma", "送り側ガンマ補正 (想定 γ)", 1, 3.5, 0.05),
    ],
  },
  {
    title: "信号劣化 (同期・色信号)",
    note: "送出側の各信号要素に個別の揺れ・レベル減衰・雑音を加える。信号は等化パルス・切り込み付き垂直同期・VBI を含む全ラスタで作り、垂直同期の減衰・雑音は幅広パルスそのものに掛かる。受像機の垂直同期分離が取り損ねると画面が流れる。",
    controls: [
      r("signal.vertical_sync.jitter", "垂直同期ジッタ", 0, 5, 0.05, "line"),
      r("signal.vertical_sync.attenuation_pct", "垂直同期レベル減衰", 0, 100, 1, "%"),
      r("signal.vertical_sync.noise_ire", "垂直同期雑音", 0, 40, 0.1, "IRE rms"),
      r("signal.horizontal_sync.jitter", "水平同期ジッタ", 0, 12, 0.1, "smp"),
      r("signal.horizontal_sync.attenuation_pct", "水平同期レベル減衰", 0, 100, 1, "%"),
      r("signal.horizontal_sync.noise_ire", "水平同期雑音", 0, 40, 0.1, "IRE rms"),
      r("signal.color_burst.jitter", "カラーバースト位相ジッタ", 0, 90, 0.5, "° rms"),
      r("signal.color_burst.attenuation_pct", "カラーバーストレベル減衰", 0, 100, 1, "%"),
      r("signal.color_burst.noise_ire", "カラーバースト雑音", 0, 20, 0.1, "IRE rms"),
      r("signal.chroma_subcarrier.jitter", "色副搬送波位相ジッタ", 0, 90, 0.5, "° rms"),
      r("signal.chroma_subcarrier.attenuation_pct", "色副搬送波レベル減衰", 0, 100, 1, "%"),
      r("signal.chroma_subcarrier.noise_ire", "色副搬送波雑音", 0, 20, 0.1, "IRE rms"),
    ],
  },
  {
    title: "VBI (帰線区間のデータ・試験信号)",
    note: "画面外 (垂直帰線区間) に重畳する信号。受像機の垂直ホールドがずれて画面が流れたとき、画面位置を上げたとき、くし形フィルタやドロップアウト補償が隣のラインを使うときに見えてくる。テープにもそのまま記録される。",
    controls: [
      b("vbi.enabled", "VBI 信号を載せる"),
      b("vbi.closed_caption", "字幕 (EIA-608、NTSC ライン 21 / 284)"),
      { kind: "text", path: "vbi.caption_text", label: "字幕の文 (\\n で改行)", placeholder: "RARVS CLOSED CAPTION TEST" },
      {
        kind: "select", path: "vbi.caption_mode", label: "字幕の送り方",
        options: [
          { value: "pop_on", label: "ポップオン (1 行ずつ表示)" },
          { value: "roll_up", label: "ロールアップ (3 行で流す)" },
          { value: "paint_on", label: "ペイントオン (届いた順に描く)" },
        ],
      },
      r("vbi.caption_channel", "字幕の送出チャンネル (CC1〜CC4)", 1, 4, 1),
      b("vbi.vits", "VITS (試験信号)"),
      b("vbi.vitc", "VITC (タイムコード)"),
      b("vbi.teletext", "文字多重 (PAL WST / NTSC NABTS・JTES)"),
      {
        kind: "select", path: "vbi.teletext_system", label: "NTSC 文字多重の方式",
        options: [
          { value: "nabts", label: "NABTS (北米)" },
          { value: "jtes", label: "JTES (日本の文字放送)" },
        ],
      },
      r("vbi.teletext_lines", "文字多重のライン数", 1, 16, 1, "line"),
      r("vbi.jtes_program", "JTES: 送る番組番号", 0, 999, 1),
      { kind: "text", path: "vbi.jtes_header", label: "JTES: ヘッダ文", placeholder: "RARVS モジホウソウ" },
      { kind: "markup", path: "vbi.jtes_pages", label: "JTES: ページ (--- の行で区切る)" },
      b("vbi.jtes_superimpose", "JTES: スーパー (映像に重ねる)"),
      b("vbi.wss", "WSS / CGMS-A (画面サイズ識別)"),
    ],
  },
  {
    title: "再生 NR (高級 VCR)",
    note: "YNR は 1H 遅延線を使うアナログの HQ 回路、3D-DNR はフレームメモリを使うデジタル回路。どちらも差の小さい成分だけをノイズとして引く。",
    controls: [
      r("decoder.ynr_strength", "YNR (ライン相関)", 0, 1, 0.01),
      r("decoder.dnr_strength", "デジタル 3D-DNR", 0, 1, 0.01),
      r("decoder.dnr_motion_threshold_ire", "DNR: 動き判定", 0.5, 20, 0.5, "IRE"),
      r("decoder.nr_bits", "NR ADC/DAC ビット数 (0 = 量子化なし)", 0, 10, 1, "bit"),
    ],
  },
  {
    title: "受像機 (デコーダ)",
    controls: [
      {
        kind: "select", path: "decoder.yc_separation", label: "Y/C 分離",
        options: [
          { value: "notch", label: "ノッチ (ドットクロール)" },
          { value: "comb", label: "くし形 (NTSC 1H / PAL 2H)" },
          { value: "comb_adaptive", label: "適応くし形 (横縞の境目にドット)" },
          { value: "adaptive2d", label: "2 次元適応 (水平・垂直・斜め切替)" },
          { value: "comb3d", label: "3 次元 (画面バッファ)" },
        ],
      },
      b("decoder.motion_adaptive", "3D: 動き適応"),
      {
        kind: "select", path: "decoder.motion_fallback", label: "3D: 動き部分の分離",
        options: [
          { value: "comb", label: "くし形" },
          { value: "comb_adaptive", label: "適応くし形" },
          { value: "adaptive2d", label: "2 次元適応" },
        ],
      },
      r("decoder.motion_threshold_ire", "3D: 動き検出しきい値", 0.5, 20, 0.5, "IRE"),
      r("decoder.frame_buffer_bits", "3D: バッファのビット数 (0 = なし)", 0, 12, 1, "bit"),
      r("decoder.chroma_bw_mhz", "色差帯域", 0.2, 3, 0.05, "MHz"),
      r("decoder.luma_shelf_db", "輝度ハイシェルフ", -12, 12, 0.5, "dB"),
      r("decoder.luma_shelf_mhz", "輝度ハイシェルフ周波数", 0.5, 5, 0.1, "MHz"),
      r("decoder.chroma_shelf_db", "色差ハイシェルフ", -12, 12, 0.5, "dB"),
      r("decoder.chroma_shelf_mhz", "色差ハイシェルフ周波数", 0.1, 2, 0.05, "MHz"),
      {
        kind: "select", path: "decoder.setup", label: "受像機のセットアップ",
        options: [
          { value: "auto", label: "方式の標準 (NTSC 7.5 / PAL 0 IRE)" },
          { value: "ire7_5", label: "7.5 IRE (RS-170A / SMPTE 170M)" },
          { value: "ire0", label: "0 IRE (旧 NTSC-J)" },
        ],
      },
      {
        kind: "select", path: "decoder.white_point", label: "受像機の色温度",
        options: [
          { value: "d65", label: "D65 (SMPTE 170M)" },
          { value: "d93", label: "D93 (9300 K + 27 MPCD・日本)" },
        ],
      },
      r("decoder.gamma", "受像機のガンマ γ", 1, 3.5, 0.05),
      {
        kind: "select", path: "decoder.chroma_demod", label: "色復調方式",
        options: [
          { value: "iq", label: "I/Q (同帯域・理想)" },
          { value: "iq_wide", label: "I/Q (I 広帯域・Q 狭帯域)" },
          { value: "ry_by", label: "R-Y・B-Y 2 軸 (IC 時代)" },
          { value: "xz", label: "X・Z 2 軸 (真空管時代)" },
        ],
      },
      r("decoder.narrow_bw_mhz", "狭帯域側の色差帯域", 0.1, 1.5, 0.05, "MHz"),
      r("decoder.xz_x_axis_deg", "X 復調軸", 0, 180, 0.1, "°"),
      r("decoder.xz_x_gain", "X 復調利得", 0, 4, 0.01),
      r("decoder.xz_z_axis_deg", "Z 復調軸", -90, 90, 0.1, "°"),
      r("decoder.xz_z_gain", "Z 復調利得", 0, 4, 0.01),
      r("decoder.xz_cathode_k", "共通カソード結合 k", 0, 0.333, 0.001),
      b("decoder.acc", "ACC"),
      b("decoder.color_killer", "カラーキラー"),
      {
        kind: "select", path: "decoder.color_killer_mode", label: "カラーキラーの判定",
        options: [
          { value: "phase", label: "バーストの位相 (雑音に強い)" },
          { value: "amplitude", label: "バーストの振幅 (ラインごと)" },
        ],
      },
      r("decoder.color_killer_threshold_ire", "カラーキラー検出閾値", 0, 40, 0.5, "IRE"),
      r("decoder.h_pll", "水平 AFC 追従", 0, 1, 0.01),
      r("decoder.burst_pll", "色副搬送波 PLL 追従", 0.02, 1, 0.01),
      b("decoder.pal_delay_line", "PAL 遅延線"),
      r("decoder.contrast", "コントラスト", 0, 2, 0.01),
      r("decoder.brightness", "明るさ", -0.5, 0.5, 0.01),
      r("decoder.saturation", "色の濃さ", 0, 3, 0.01),
      r("decoder.hue_deg", "色相", -180, 180, 1, "°"),
      r("decoder.v_hold_pct", "垂直ホールド", -30, 30, 0.1, "%"),
      r("decoder.v_sync_window", "垂直同期の引き込み範囲", 0.02, 0.9, 0.01),
      r("decoder.v_integrator_us", "垂直同期分離の積分時定数", 2, 200, 1, "µs"),
      r("decoder.vertical_position", "画面の上下位置", -30, 30, 0.5, "line"),
      b("decoder.caption_display", "字幕デコーダ (ライン 21 / 284)"),
      r("decoder.caption_channel", "字幕デコーダのチャンネル (CC1〜CC4)", 1, 4, 1),
      { kind: "font", path: "decoder.caption_font", label: "字幕デコーダのフォント" },
      b("decoder.teletext_display", "文字放送受信機 (JTES)"),
      r("decoder.teletext_program", "文字放送: 番組番号", 0, 999, 1),
      r("decoder.teletext_page", "文字放送: ページ", 1, 99, 1),
      b("decoder.teletext_reveal", "文字放送: 隠された部分を表示"),
      { kind: "font", path: "decoder.teletext_font", label: "文字放送: フォント", without: "5x7" },
    ],
  },
  {
    title: "受像機: 発振器 (クロック)",
    note: "受像機の水晶・セラミック振動子などの周波数誤差。ppm は公称周波数に対する比 (色副搬送波 NTSC で 1 ppm ≒ 3.58 Hz、水平で 1 ppm ≒ 0.016 Hz)。ずれ・ドリフト・ワウ・フラッタは周波数に、ジッタはラインごとの時間に掛かる。",
    controls: [
      r("decoder.clocks.chroma.offset_ppm", "色副搬送波 VCXO: 周波数ずれ", -300, 300, 0.5, "ppm"),
      r("decoder.clocks.chroma.drift_ppm", "色副搬送波 VCXO: ドリフト", 0, 50, 0.5, "ppm rms"),
      r("decoder.clocks.chroma.drift_time_s", "色副搬送波 VCXO: ドリフトの時間", 0.1, 600, 0.1, "s"),
      r("decoder.clocks.chroma.wow_ppm", "色副搬送波 VCXO: ワウ", 0, 50, 0.5, "ppm"),
      r("decoder.clocks.chroma.wow_hz", "色副搬送波 VCXO: ワウの周波数", 0.05, 5, 0.05, "Hz"),
      r("decoder.clocks.chroma.flutter_ppm", "色副搬送波 VCXO: フラッタ", 0, 50, 0.5, "ppm"),
      r("decoder.clocks.chroma.flutter_hz", "色副搬送波 VCXO: フラッタの周波数", 1, 120, 0.5, "Hz"),
      r("decoder.clocks.chroma.jitter_ns", "色副搬送波 VCXO: ジッタ", 0, 50, 0.5, "ns rms"),
      r("decoder.clocks.horizontal.offset_ppm", "水平発振器: 周波数ずれ", -50000, 50000, 10, "ppm"),
      r("decoder.clocks.horizontal.drift_ppm", "水平発振器: ドリフト", 0, 5000, 10, "ppm rms"),
      r("decoder.clocks.horizontal.drift_time_s", "水平発振器: ドリフトの時間", 0.1, 600, 0.1, "s"),
      r("decoder.clocks.horizontal.wow_ppm", "水平発振器: ワウ", 0, 5000, 10, "ppm"),
      r("decoder.clocks.horizontal.wow_hz", "水平発振器: ワウの周波数", 0.05, 5, 0.05, "Hz"),
      r("decoder.clocks.horizontal.flutter_ppm", "水平発振器: フラッタ", 0, 5000, 10, "ppm"),
      r("decoder.clocks.horizontal.flutter_hz", "水平発振器: フラッタの周波数", 1, 120, 0.5, "Hz"),
      r("decoder.clocks.horizontal.jitter_ns", "水平発振器: ジッタ", 0, 1000, 5, "ns rms"),
      r("decoder.clocks.vertical.offset_ppm", "垂直発振器: 周波数ずれ", -100000, 100000, 100, "ppm"),
      r("decoder.clocks.vertical.drift_ppm", "垂直発振器: ドリフト", 0, 20000, 100, "ppm rms"),
      r("decoder.clocks.vertical.drift_time_s", "垂直発振器: ドリフトの時間", 0.1, 600, 0.1, "s"),
      r("decoder.clocks.vertical.wow_ppm", "垂直発振器: ワウ", 0, 20000, 100, "ppm"),
      r("decoder.clocks.vertical.wow_hz", "垂直発振器: ワウの周波数", 0.05, 5, 0.05, "Hz"),
      r("decoder.clocks.vertical.flutter_ppm", "垂直発振器: フラッタ", 0, 20000, 100, "ppm"),
      r("decoder.clocks.vertical.flutter_hz", "垂直発振器: フラッタの周波数", 1, 120, 0.5, "Hz"),
      r("decoder.clocks.vertical.jitter_ns", "垂直発振器: ジッタ", 0, 500000, 1000, "ns rms"),
    ],
  },
  {
    title: "出力 (インターレース解除)",
    note: "方式ごとに調整項目が切り替わります。Weave と Bob はフィールド合成量、動き適応系は動き判定や補間、QTGMC は未完成の軽量実装の動き探索を調整します。",
    controls: [
      {
        kind: "select", path: "output.deinterlace", label: "方式",
        options: [
          { value: "weave", label: "Weave" },
          { value: "bob", label: "Bob" },
          { value: "single_field", label: "片フィールド (30fps)" },
          { value: "blend", label: "Blending" },
          { value: "motion_adaptive_blend", label: "Motion-adaptive Blending" },
          { value: "yadif", label: "Yadif (Yadifmod2)" },
          { value: "qtgmc", label: "QTGMC (簡易版・未完成)" },
        ],
      },
      r("output.deinterlace_params.weave_temporal_weight_pct", "Weave: 前フィールド保持", 0, 100, 1, "%"),
      r("output.deinterlace_params.bob_blend_pct", "Bob: 隣接ライン補間", 0, 100, 1, "%"),
      {
        kind: "select", path: "output.deinterlace_params.single_field_parity", label: "片フィールド: 使用フィールド",
        options: [
          { value: "even", label: "Even (上フィールド)" },
          { value: "odd", label: "Odd (下フィールド)" },
        ],
      },
      r("output.deinterlace_params.blend_strength_pct", "Blending: 平均量", 0, 100, 1, "%"),
      r("output.deinterlace_params.motion_adaptive_threshold", "M-A Blend: 動きしきい値", 1, 64, 1, "階調"),
      r("output.deinterlace_params.motion_adaptive_blend_pct", "M-A Blend: 動き部の平均量", 0, 100, 1, "%"),
      r("output.deinterlace_params.yadif_motion_threshold", "Yadif: 動きしきい値", 1, 64, 1, "階調"),
      r("output.deinterlace_params.yadif_search_radius", "Yadif: エッジ探索半径", 1, 8, 1, "px"),
      r("output.deinterlace_params.yadif_temporal_weight_pct", "Yadif: 静止部の時間合成", 0, 100, 1, "%"),
      r("output.deinterlace_params.qtgmc_block_size", "QTGMC: 動き探索ブロック", 8, 32, 4, "px"),
      r("output.deinterlace_params.qtgmc_search_radius", "QTGMC: 動き探索半径", 0, 6, 1, "px/field line"),
      r("output.deinterlace_params.qtgmc_temporal_weight_pct", "QTGMC: 時間合成", 0, 100, 1, "%"),
      r("output.deinterlace_params.qtgmc_sharpness_pct", "QTGMC: シャープネス", 0, 50, 1, "%"),
    ],
  },
  {
    title: "出力 (画面の縦横比)",
    note: "すべての経路の最終映像を 4:3 / 16:9 にして表示します。引き伸ばしはアナモルフィック (4:3 素材を 16:9 テレビで広げる)、縦横比を保つは余白を帯にします (16:9 素材を 4:3 テレビで見たときのレターボックス、4:3 素材を 16:9 で見たときのピラーボックス)。切り落とすは画面いっぱいにして、はみ出す部分を捨てます。DVD-Video の 16:9 ディスクは「ディスクの画面比」を 16:9 にして、ここで 4:3 + 縦横比を保つを選ぶとレターボックスになります。",
    controls: [
      {
        kind: "select", path: "output.screen_aspect", label: "最終画面の縦横比",
        options: [
          { value: "native", label: "経路のまま (4:3 / 16:9)" },
          { value: "four_three", label: "4:3" },
          { value: "sixteen_nine", label: "16:9" },
        ],
      },
      {
        kind: "select", path: "output.aspect_mode", label: "変換方法",
        options: [
          { value: "stretch", label: "引き伸ばす (アナモルフィック)" },
          { value: "fit", label: "縦横比を保つ (レターボックス / ピラーボックス)" },
          { value: "crop", label: "切り落とす (16:9 → 4:3 は左右、逆は上下)" },
        ],
      },
      ...bars("output.bars"),
    ],
  },
  {
    title: "キャプチャ (デジタル化)",
    note: "受像した映像をキャプチャ機器で取り込み、圧縮したときの見た目。ビットレートは 29.97 fps 換算。",
    controls: [
      b("capture.enabled", "キャプチャを通す"),
      {
        kind: "select", path: "capture.levels", label: "レベル",
        options: [
          { value: "correct", label: "正しい (16-235)" },
          { value: "washed_out", label: "黒浮き (16-235 をフル扱い)" },
          { value: "crushed", label: "黒つぶれ (フルを 16-235 扱い)" },
        ],
      },
      {
        kind: "select", path: "capture.chroma_subsampling", label: "色差間引き",
        options: [
          { value: "420", label: "4:2:0 (MPEG-2 / DVD)" },
          { value: "411", label: "4:1:1 (DV)" },
          { value: "422", label: "4:2:2" },
          { value: "444", label: "4:4:4 (なし)" },
        ],
      },
      r("capture.adc_bits", "ADC ビット数", 3, 8, 1, "bit"),
      b("capture.codec", "圧縮する"),
      {
        kind: "select", path: "capture.codec_type", label: "圧縮方式",
        options: [
          { value: "mpeg2", label: "MPEG-2" },
          { value: "mjpeg", label: "Motion JPEG" },
          { value: "h264", label: "H.264" },
          { value: "vp9", label: "VP9" },
          { value: "av1", label: "AV1" },
        ],
      },
      r("capture.bitrate_kbps", "ビットレート", 200, 15000, 50, "kbps"),
      r("capture.gop", "GOP 長", 1, 300, 1, "frame"),
      r("capture.motion_search", "動き探索範囲", 0, 32, 1, "px"),
      r("capture.rate_control", "レート制御の追従", 0, 1, 0.01),
      r("capture.frame_drop_rate", "コマ落ち", 0, 0.3, 0.001),
    ],
  },
  {
    title: "音声 (再生・書き出し時)",
    note: "動画ファイルの再生と書き出し時に音声トラックへ適用する。",
    controls: [
      b("audio.enabled", "音声を加工する"),
      {
        kind: "select", path: "audio.mode", label: "音声トラック",
        options: [
          { value: "linear", label: "リニア (ノーマル, ステレオ)" },
          { value: "hifi", label: "Hi-Fi (ステレオ)" },
          { value: "digital", label: "デジタル (DV / DVD)" },
        ],
      },
      b("audio.video_sync", "映像と欠陥を共有"),
      b("audio.rf_sync", "RF のレベルに連動したノイズ"),
      r("audio.low_cut_hz", "低域カット", 20, 400, 1, "Hz"),
      r("audio.high_cut_hz", "高域カット", 2000, 20000, 100, "Hz"),
      r("audio.tape_speed", "テープ速度 (SP 比)", 0.2, 1.5, 0.01),
      r("audio.head_gap_um", "音声ヘッドのギャップ", 0.2, 5, 0.05, "µm"),
      r("audio.head_spacing_um", "音声ヘッドの汚れ (スペーシング)", 0, 3, 0.01, "µm"),
      r("audio.drive_db", "録音レベル", -12, 18, 0.5, "dB"),
      r("audio.bias_level", "交流バイアス", 0, 6, 0.05, "×Hc"),
      r("audio.hiss_db", "ヒス", -90, 0, 0.5, "dBFS"),
      {
        kind: "select", path: "audio.hiss_color", label: "ヒスの色",
        options: [
          { value: "white", label: "ホワイト (平坦)" },
          { value: "pink", label: "ピンク (1/f)" },
          { value: "brown", label: "ブラウン (1/f²)" },
        ],
      },
      r("audio.warmth", "温かみ", 0, 1, 0.01),
      r("audio.wow_pct", "ワウ", 0, 2, 0.01, "%"),
      r("audio.flutter_pct", "フラッタ", 0, 1, 0.01, "%"),
      r("audio.dropout_rate", "ドロップアウト", 0, 3, 0.01, "/s"),
      r("audio.hifi_buzz", "Hi-Fi バズ", 0, 2, 0.01),
      r("audio.hifi_rf_noise_db", "FM RF ノイズ", -120, 0, 0.5, "dBFS"),
      r("audio.hifi_preemphasis_us", "FM プリエンファシス", 10, 150, 1, "µs"),
      r("audio.hifi_deviation_khz", "FM 周波数偏移", 50, 250, 1, "kHz"),
      r("audio.hifi_compand", "FM コンパンダ", 0, 1, 0.01),
      r("audio.hum_db", "電源ハム", -90, -20, 0.5, "dBFS"),
      r("audio.hum_hz", "電源周波数", 50, 60, 10, "Hz"),
      r("audio.agc", "AGC", 0, 1, 0.01),
      r("audio.sample_rate_hz", "ADC サンプリング", 8000, 48000, 1000, "Hz"),
      r("audio.bits", "ADC ビット数", 4, 24, 1, "bit"),
      b("audio.mono", "モノラル"),
      b("audio.digital_adpcm", "ADPCM 圧縮"),
      r("audio.digital_adpcm_bits", "ADPCM ビット数", 3, 4, 1, "bit"),
      r("audio.digital_error_rate", "誤りの頻度", 0, 5, 0.01, "/s"),
      r("audio.digital_burst_ms", "誤りの長さ (平均)", 10, 1000, 10, "ms"),
      r("audio.digital_frame_ms", "音声フレーム長", 5, 100, 1, "ms"),
      r("audio.digital_mute", "無音 (音飛び) の重み", 0, 1, 0.01),
      r("audio.digital_repeat", "繰り返しの重み", 0, 1, 0.01),
      r("audio.digital_noise", "復号ノイズの重み", 0, 1, 0.01),
      r("audio.codec_kbps", "AAC ビットレート", 16, 320, 8, "kbps"),
    ],
  },
];

// ---- 経路の有効化 (詳細モードの先頭メニュー) ----
// パイプラインの各段を丸ごと通す / 通さないスイッチ。groups の bool からラベルを引くので、
// チェックボックスの文言を変えてもここは直さなくてよい。
export type PathSwitch = {
  path: string;
  label: string;
  /** VHS / NTSC の代わりに通す経路 */
  alt: boolean;
};

const extraSwitchLabels: Record<string, string> = { "crt.enabled": "シェーダーを掛ける" };
const pathSwitchLabels = new Map<string, string>(
  groups.flatMap((g) => g.controls.flatMap((c) => (c.kind === "bool" ? [[c.path, c.label] as const] : []))),
);

const pathSwitch = (path: string): PathSwitch => ({
  path,
  label: pathSwitchLabels.get(path) ?? extraSwitchLabels[path] ?? path,
  alt: false,
});

/** 詳細モードの先頭に並べる経路スイッチ (処理の流れの順) */
export const pathSwitches: PathSwitch[] = [
  ...["muse.enabled", "wvhs.enabled", "dvd.enabled", "ld.enabled", "ced.enabled", "vcd.enabled"].map(pathSwitch).map((s) => ({ ...s, alt: true })),
  ...["input.enabled", "camera.enabled", "encoder.enabled", "vbi.enabled", "tape.enabled", "tbc.enabled", "rf.enabled", "cable.enabled", "osd.enabled", "capture.enabled", "audio.enabled", "crt.enabled"].map(pathSwitch),
];

// ツールチップ用の説明 (path → 説明文)。
export const help: Record<string, string> = {
  // MUSE
  "muse.enabled":
    "ITU-R BO.786 の MUSE 方式でエンコードし、伝送路を通してデコードする (crates/rarvs-muse)。入力は処理格子 1122×1032 に合わせ、30 フレーム/s で処理する。" +
    "有効な間は VHS / NTSC の経路のパラメータは効かない (静止画の配置と書き出し時の音声は効く)。",
  "muse.gpu":
    "エンコード → 伝送路 → デコードを GPU (crates/rarvs-muse の Slang シェーダー) で行う。結果は CPU 版とほぼ同じ (丸めの差だけ、8 ビットで 0.01 LSB 程度)。" +
    "伝送路の雑音は乱数の作り方が違うので、CPU 版とは統計的にしか一致しない。使える GPU が無ければ CPU で処理する。",
  "muse.emphasis": "送出側で線形・非線形エンファシスを掛け、受信側で戻す。切ると伝送路の雑音がそのまま画に出る。",
  "muse.motion_vectors": "前フレームとの全探索で画面全体の動き (パン) を推定し、制御信号で送る。デコーダは静止部の補間でこれを使って動き補償する。切るとゼロを送る (ハイビジョン LD の実信号と同じ)。",
  "muse.auto_motion_info": "制御信号の動き情報 (b16–b18) を前フレームとの差から決める。切ると常に「完全静止」を送る。",
  "muse.decoder_mode":
    "フルスペックは静止部 (フレーム間・フィールド間補間) と動き部 (フィールド内補間) を動き検出で混ぜる。簡易型は常に動き部で、静止画でも解像度が落ちる。すべて静止部は動くところに櫛状の乱れが出る。",
  "muse.motion_threshold_low": "フレーム差 (低域通過後) がこれ以下の画素は静止部として扱う。制御信号で低感度が指定されたフィールドでは 2 倍になる。",
  "muse.motion_threshold_high": "フレーム差がこれ以上の画素は動き部として扱う。下限との間は混ぜる。",
  "muse.noise": "伝送路 (衛星 FM の復調後など) の白色雑音。同期・制御信号にも乗るので、大きくすると制御信号の誤りや動き検出の誤動作も起きる。",
  "muse.gain_error_pct": "伝送路の利得の誤差。受信側はクランプラインと制御信号のレベルから利得を推定して戻す。",
  "muse.channel_filter": "エンコーダとデコーダの間に水平ローパスフィルタを入れる。オフなら帯域制限を行わない。",
  "muse.channel_mhz": "伝送路の水平帯域。標本化周波数 16.2 MHz のナイキスト周波数 (8.1 MHz) 以下で設定する。狭くすると細部がぼけ、同期や制御信号にも影響する。",
  // DVD-Video
  "dvd.enabled":
    "DVD-Video の経路を通す。入力映像を実際の MPEG-2 / MPEG-1 エレメンタリストリームとして符号化し、" +
    "ディスクの傷・読み取り誤り (PI/PO の ECC) を経て復号し、プレイヤーの映像出力を受像機へつなぐ。" +
    "MUSE / W-VHS / Video CD が有効なときはそちらが優先。音声と VOB/IFO のナビゲーションは未実装。",
  "dvd.aspect":
    "ディスクに記録された画面の縦横比。16:9 は横に圧縮したアナモルフィック記録で、" +
    "16:9 テレビでは横に引き伸ばして表示する。4:3 テレビでは、出力の「最終画面の縦横比」を 4:3・" +
    "「変換方法」を縦横比を保つにすると、上下に黒帯の入ったレターボックスになる。",
  "dvd.video":
    "映像コーデック。MPEG-2 は 720×480/576 (Main Profile @ Main Level)。" +
    "MPEG-1 は DVD-Video の MPEG-1 モードで 352×240/288、4:3、ビットレート上限 1.856 Mbps。" +
    "コーデックを選ぶと目標ビットレートも規格の上限 (MPEG-1 1.856 / MPEG-2 9.8 Mbps) に合わせる。" +
    "MPEG-1 ではフィールド動き補償と GPU の画素処理は使わず、半画素のフレーム動き補償になる。",
  "dvd.output":
    "プレイヤーから受像機への接続。コンポジットは Y/C 分離のクロスカラー、S 映像は Y/C 分離、" +
    "コンポーネントは色差をそのまま渡す。ダイレクト (HDMI) はアナログの符号化を通さず、DAC と色差補間だけを掛ける。",
  "dvd.rate_mode":
    "レート制御の方法。目標ビットレートは DVD-Video の規格に沿う。固定 Q は Q 値を直接指定する非標準モードで、" +
    "ビットレートの代わりに量子化スケールを固定するため、符号量は映像に応じて変わる (規格準拠のプレイヤーでの再生は保証されない)。MPEG-1 / MPEG-2 の両方に適用される。",
  "dvd.bitrate_kbps":
    "映像の目標ビットレート。設定範囲は 200 kbps〜9.8 Mbps。低いほど量子化が粗くなり、ブロックノイズとモスキートノイズが増える。" +
    "MPEG-1 モードでは 1.856 Mbps に制限される。固定 Q モードではレート制御には使わず、sequence header の公称値になる。",
  "dvd.q":
    "固定 Q モードの量子化スケール (1〜31)。小さいほど高画質で符号量が増え、大きいほど粗くなる。" +
    "I / P / B すべてに同じ値を直接用いる。このモードは DVD-Video の規格外で、目標ビットレート制御は行わない。",
  "dvd.gop_frames": "I フレームの間隔。長いほど符号量が減るが、誤りやシーン切替の影響が長く続き、I フレームで画質が周期的に変わる (ポンピング)。",
  "dvd.motion_search": "P / B フレームの動き探索範囲 [画素]。広いほど速いパンに追従するが、符号量と処理時間が増える。0 で動き補償なし。",
  "dvd.b_frames": "アンカー (I/P) の間に挟む B フレームの枚数。多いほど符号量は減るが、並べ替えの遅延と B 特有の劣化が増える。",
  "dvd.field_motion":
    "MPEG-2 でフィールド単位の動き補償も試す。インターレース素材の縦の動き・細部でフレーム予測より有利。" +
    "MPEG-1 モードでは使わない (フレーム予測のみ)。",
  "dvd.rate_control":
    "レート制御の追従の速さ。大きいほど目標ビットレートへ速く戻るが、場面ごとに量子化スケールが動いて画質が「呼吸」する。" +
    "固定 Q モードでは使わない。",
  "dvd.read_error_rate":
    "ECC で直る程度の小さい読み取り誤りの頻度。PI/PO の訂正能力内なら画に影響しない。" +
    "ECC を切ると 1 ビットの誤りでも復号結果が化ける。",
  "dvd.scratch_rate": "傷・指紋などによるバースト誤りの頻度。ECC の訂正能力を超えると、その区間のマクロブロックが失われる。",
  "dvd.scratch_length": "バースト誤り 1 回の平均の長さ [バイト]。長いほどスライスをまたいで失われ、画面の広い範囲が前のフレームで止まる。",
  "dvd.scratch_density": "バースト区間内で実際にビットが化ける割合。ECC が見逃したときの崩れ方の激しさになる。",
  "dvd.ecc":
    "DVD の PI/PO 誤り訂正を行う。短い誤りは直り、長い誤りは検出して修整 (前のフレームで埋める) に回る。" +
    "切ると誤りはすべて化けたまま復号される。",
  "dvd.ecc_miss": "訂正しきれない誤りを検出し損ねる確率。見逃すと化けたデータがそのまま復号され、ブロックノイズや色ずれになる。",
  "dvd.concealment": "復号できないマクロブロックを前のフレームの同じ位置で埋める。動く映像ではモザイク状の残像になる。切るとでたらめな画が出る。",
  "dvd.dac_bits": "プレイヤーの映像 DAC のビット数。少ないほど階調に段 (バンディング) が出る。8 bit が通常、10 bit は高級機。",
  "dvd.chroma_interpolation": "色差を補間してアップサンプルする。切ると最近傍になり、色の境界がブロック状になる。",
  "dvd.gpu": "RGB→YUV・プレイヤー出力・MPEG-2 の動き探索を GPU で行う。符号化・復号の可変長符号は CPU のまま。MPEG-1 モードでは使わない。",
  // LaserDisc
  "ld.enabled":
    "LaserDisc (LaserVision) の経路を通す。入力映像を工場録音相当のコンポジットとしてディスクに載せ、" +
    "CAV/CLV の回転・半径・線速度から読み出し位置を決め、ビデオ FM (NTSC 8.1 MHz / PAL 7.1 MHz) と VBI の 24/40-bit コードを経て、" +
    "Disc Rot・ゴミ・傷によるドロップアウト、DOC、TBE、TBC、受像機まで通す。音声 (AFM/CX/EFM) は作らない。" +
    "MUSE / W-VHS が有効なときはそちらが優先。",
  "ld.disc.disc_type":
    "CAV は 1 フレーム = 1 回転で、半径がフレームごとにトラックピッチずつ増える。CLV は線速度一定で、" +
    "半径がフレームの平方根で増える。CAV はスチル・コマ送りに向き、CLV は片面の再生時間が長い。",
  "ld.disc.size":
    "12 インチは番組領域の最大半径 145 mm、8 インチは 96 mm。どちらも番組開始は半径 55 mm。",
  "ld.disc.side":
    "ステータスコードの面ビットだけを変える。物理的な位置や回転方向は変えない。",
  "ld.disc.track_pitch_um": "トラックピッチ。規格は 1.6 µm。広げると同じ回転数で半径が速く増え、再生時間が短くなる。",
  "ld.disc.linear_velocity_mps": "CLV の線速度。0 で自動 (NTSC 11.0 / PAL 9.0 m/s)。規格は NTSC 10.1–11.4、PAL 8.4–9.5 m/s。",
  "ld.disc.start_picture": "CAV の最初のピクチャ番号。24/40-bit コードとステータス表示だけに効き、物理位置は常に半径 55 mm から始まる。",
  "ld.disc.chapter": "チャプタ番号 (0–79)。VBI のチャプタコードにストップビット 1 で入る。",
  "ld.disc.cx": "CX 方式のステータス (DC = CX あり、BA = なし)。音声は復調しないので、コードだけに反映する。",
  "ld.disc.audio_mode": "音声モードのステータス X4 (ステレオ 0 / モノラル 1 / 二か国語 3 / Ch1 モノラルダンプ 8)。音声そのものは作らない。",
  "ld.disc.teletext": "文字放送のステータス X33。文字放送の信号は作らない。",
  "ld.disc.copy_permitted": "コピー許可のステータス X34。オフでコピー禁止。",
  "ld.channel.cnr_db": "RF 搬送波対雑音比。低いほど FM 復調後の雑音が増え、DOC を切ると砂嵐になる。",
  "ld.channel.response_mhz": "再生低域の帯域。0 で自動 (NTSC 4.2 / PAL 5.0 MHz)。狭いほど細部がぼける。",
  "ld.channel.tbe_scale": "規格の時間軸誤差 (CAV 10→4 µs、CLV 10/12 µs p-p) に対する倍率。0 で時間軸誤差なし。",
  "ld.channel.tbc": "プレイヤーのライン TBC。時間軸誤差と欠陥のサーボ揺れを、補正範囲内で水平同期に合わせて戻す。",
  "ld.channel.tbc_window_us": "TBC のラインメモリの余裕 (片側)。これを超えたずれは残る。",
  "ld.channel.doc": "ドロップアウト補償。RF がしきい値以上に落ちた区間を、色の位相が揃う前のライン (NTSC は 2 本前、PAL は 4 本前) で置き換える。切ると FM 閾値雑音がそのまま出る。",
  "ld.channel.doc_threshold_db": "DOC が検出する RF の低下。小さいほど弱い傷も補償し、大きいほど砂嵐が残る。",
  "ld.defects.pinholes": "プレス起因の微小なピンホール (1–8 µm)。短いドロップアウトとしてスパークルになる。",
  "ld.defects.dust": "ディスク表面のゴミ。直径は対数正規分布で、弦長 / 線速度の長さのドロップアウトになる。",
  "ld.defects.dust_size_um": "ゴミ直径の中央値。対数正規 (σ = 0.5) で 10 µm–3 mm に収める。",
  "ld.defects.scratches": "傷の本数。円周方向は長い連続ドロップアウト、半径方向は 1 回転ごとに短いドロップアウトになる。",
  "ld.defects.scratch_length_mm": "傷の長さ。25 µm 間隔の点列としてディスク座標に置く。",
  "ld.defects.scratch_width_um": "傷の幅。読み出し半径がこの帯に入る区間だけがドロップアウトになる。",
  "ld.defects.scratch_radial": "各傷を半径方向にする確率。0 で円周方向、1 で半径方向、間は混在。",
  "ld.defects.rot_areas": "Disc Rot の領域の数。領域内は反射率が下がり、多数の微小ピンホールがスパークルになる。",
  "ld.defects.rot_size_mm": "Rot 領域の半径。領域内のピンホール密度は面積に比例する。",
  "ld.defects.rot_severity": "Rot の進行度。反射率低下 (最大 30%) とピンホール密度 (2000 個/cm²) に比例する。",
  // CED
  "ced.enabled":
    "RCA SelectaVision CED の経路を通す。入力映像を 1.53 MHz の埋め込み副搬送波の信号に直して溝の凹凸として刻み、針の動きと静電容量の読み取り、FM 復調、プレイヤーの補正回路、受像機まで計算する。音声は作らない。MUSE / W-VHS / LaserDisc が有効なときはそちらが優先。",
  "ced.disc.start_minutes":
    "再生を始める位置。外周から始まり、内周ほど溝の速度が落ちて信号の波長が短くなるので、ノイズが増える。60 分が片面の終わり。",
  "ced.disc.eccentricity_um":
    "回転の中心と溝の中心のずれ。1 回転 (4 フレーム) に 1 回、時間軸が伸び縮みする。普段はアームストレッチャーが打ち消す。",
  "ced.disc.warp_mm":
    "ディスクの反りの山から谷まで。針のアームが上下すると針先が前後にも動き、時間軸の揺れになる。規格は 0.5 mm 以下。",
  "ced.disc.waviness_um":
    "盤面の細かい凹凸 (rms)。針が追いつけないほど大きいと針が浮き、横縞のノイズになる。針圧が軽いほど浮きやすい。",
  "ced.stylus.tracking_force_mg":
    "針を溝に押さえる力。標準は 65 mg。軽いと、うねりやゴミで浮きやすく、溝飛びも増える。",
  "ced.stylus.wear":
    "電極の先が減って溝から離れる度合い。短い波長ほど弱くなるので、内周や明るい部分からノイズに埋もれる。",
  "ced.channel.cnr_db":
    "盤面の粗さによる雑音の量 (最内周・5 MHz・30 kHz 帯域での値)。標準は 44.5 dB。",
  "ced.channel.signal_depth_nm":
    "溝に刻む信号の凹凸の山から谷まで。標準は 85 nm。浅いと針が溝に近づき、高い周波数の減りも変わる。",
  "ced.channel.audio":
    "映像と一緒に刻む音声の搬送波。音声は再生しないが、NLAC を切ると映像に細かい縦縞 (サウンドビート) として漏れる。",
  "ced.player.arm_stretcher":
    "針のアームを溝の方向に動かして、芯ずれや反りによる時間軸の揺れを打ち消す。切ると、くし形フィルタの 1 ライン前の信号と位置が合わず、色が輝度に漏れる。",
  "ced.player.color_pll":
    "残った時間軸の揺れに合わせて色副搬送波の変換周波数を動かす。切ると色相が画面の上下や時間で流れる。",
  "ced.player.defect_correction":
    "搬送波が途切れたところを 1 ライン前の信号で置き換える。数ラインを超えて続くと、置き換えるたびに 0.3 µs ずつ右へずれる。",
  "ced.player.defect_threshold_db":
    "搬送波がこれより弱くなった区間を欠陥とみなす。周波数が 2.5〜8.3 MHz を外れたときは、強さにかかわらず欠陥とみなす。",
  "ced.player.nlac":
    "音声搬送波で針と溝の間隔が変わり、映像の搬送波の位相が揺れる分を打ち消す。",
  "ced.player.groove_correction":
    "ディスクに記録されたフィールド番号 (DAXI) を読み、針が前の溝に戻ったら 2 本先へ進める。切ると、同じ場面を繰り返すことがある。",
  "ced.player.coring_ire":
    "これより小さい輝度の細かい変化を消す。ノイズが減るが、草や布の淡い模様も消える。",
  "ced.defects.dust":
    "溝に付いたゴミ。小さい粒は短い横筋になり、2〜5 µm の粒は針の下に挟まって長い乱れを作る。溝の間隔より大きい粒は、4 フレームごとに画面の同じ位置に戻ってくる。",
  "ced.defects.dust_size_um":
    "ゴミの平均の直径。小さい粒ほど多い指数分布。8 µm を超えると針が跳ね、15 µm を超えると溝飛びが起きる。",
  "ced.defects.scratches":
    "盤面の傷の本数。溝を横切る傷は、4 フレームごとに少しずつ動く短い筋になる。",
  "ced.defects.scratch_length_mm":
    "傷の長さ。長いほど多くの溝にかかり、画面に出続ける時間が延びる。",
  "ced.defects.scratch_width_um":
    "傷の幅。広いほど針が強く跳ね、乱れが下のラインまで続く。",
  // Video CD
  "vcd.enabled":
    "Video CD 2.0 の経路を通す。入力映像を MPEG-1 (352×240/288、1152 kbps) で符号化し、" +
    "MPEG-1 System のパック / PES に多重化、CD-ROM XA Mode 2 Form 2 の 2324 バイトセクターに載せて、" +
    "傷・読み取り誤りを経て復号する。出力はダイレクト映像で、受像機のアナログ処理は通さない。" +
    "DVD-Video / MUSE / W-VHS が有効なときはそちらが優先。音声は未実装。",
  "vcd.bitrate_kbps": "MPEG-1 映像の目標ビットレート。Video CD 2.0 の規格値は 1152 kbps。低いほどブロックノイズが増える。",
  "vcd.gop_frames": "I フレームの間隔。Video CD は 15 前後が普通。長いほど符号量は減るが、誤りやシーン切替の影響が長く続く。",
  "vcd.motion_search": "P / B フレームの半画素動き探索の範囲 [画素]。広いほど速い動きに追従するが、符号量と処理時間が増える。",
  "vcd.b_frames": "アンカー (I/P) の間に挟む B フレームの枚数。多いほど符号量は減るが、並べ替えの遅延が増える。",
  "vcd.rate_control": "レート制御の追従の速さ。大きいほど目標ビットレートへ速く戻り、画質が場面ごとに呼吸する。",
  "vcd.concealment": "復号できないマクロブロックを前のフレームで埋める。セクター誤りでスライスが失われたときの崩れを抑える。",
  "vcd.disc.read_error_rate": "CD の CIRC / EDC で直る程度の小さい読み取り誤りの頻度。訂正能力内なら画に影響しない。",
  "vcd.disc.scratch_rate": "傷・指紋などによるバースト誤りの頻度。訂正能力を超えると PES やスライスが失われる。",
  "vcd.disc.scratch_length": "バースト誤り 1 回の平均の長さ [バイト]。長いほどパック / PES をまたいで失われ、フレーム全体が落ちることがある。",
  "vcd.disc.scratch_density": "バースト区間内で実際にビットが化ける割合。",
  "vcd.disc.error_correction": "CD の誤り訂正 (CIRC / EDC) を行う。短い誤りは直り、長い誤りは検出して修整に回る。切ると誤りはすべて化けたまま復号される。",
  "vcd.disc.ecc_miss": "訂正しきれない誤りを検出し損ねる確率。見逃すと化けたパックがそのまま復号され、ブロックノイズや色ずれになる。",
  // W-VHS
  "wvhs.enabled":
    "日本ビクターの W-VHS (1994) の HD モード (crates/rarvs-wvhs)。ハイビジョンの Y, Pb, Pr をフィールド内の奇数・偶数ラインで Sub / Main の 2 チャンネルに分け、それぞれ NTSC と同じライン周波数の TCI 信号 (色差 256 → 輝度 768 の時間軸圧縮多重) にして 2 トラックへ同時に FM 記録する。色差は線順次 (Sub が Pb、Main が Pr)。",
  "wvhs.rec_temporal": "記録時に 1 フレーム前との差 (逆残像) を足す。再生側のフレーム巡回型 NR と組で、静止部の雑音を約 5 dB 下げる。再生側と合わないと動く部分に逆残像や残像が出る。",
  "wvhs.play_temporal": "再生時のフレーム巡回型 NR。記録側のテンポラル・エンファシスを打ち消しながら雑音を下げる。",
  "wvhs.noise": "再生 RF のノイズ (搬送波振幅 1 に対する rms)。FM 復調後は高域ほど大きい雑音になる。",
  "wvhs.channel_mhz": "ヘッド・テープの再生伝送路の帯域。狭いと細かい模様や輪郭が鈍る。",
  "wvhs.sub_rf": "Sub トラック (フィールドの奇数ライン + Pb) の再生 RF レベル。0 にすると、ドロップアウト補償があれば Main だけで画を作る (縦の解像度が半分になり、Pb が消える)。",
  "wvhs.main_rf": "Main トラック (フィールドの偶数ライン + Pr) の再生 RF レベル。",
  "wvhs.gain_mismatch_pct": "Main トラックの復調器の利得の誤差。CAL を切ると 1 行おきの明るさむらになる。",
  "wvhs.offset_mismatch": "Main トラックの復調器のオフセットの誤差。",
  "wvhs.wow_ns": "両トラック共通のゆっくりした時間軸の変動。TBC の補正範囲に収まれば消える。",
  "wvhs.jitter_ns": "両トラック共通のラインごとのジッタ (ランダムウォーク)。",
  "wvhs.head_jitter_ns": "ヘッドごとに独立なジッタ。TBC がないとトラックごとにずれて、縦の線が 1 行おきにギザギザになる。",
  "wvhs.skew_ns": "Main トラックの Sub に対する一定の遅れ (ヘッドの取り付け位置の差)。",
  "wvhs.dropouts_per_field": "トラックあたり 1 フィールドのドロップアウトの平均個数。",
  "wvhs.dropout_us": "ドロップアウトの平均の長さ。長いものは次のラインへ続く。",
  "wvhs.clog_rate": "1 フィールドあたり、片方のヘッドが目詰まりし始める確率。目詰まりの間はそのトラックが読めない。",
  "wvhs.clog_fields": "目詰まりが続く平均のフィールド数。",
  "wvhs.tbc": "トラックごとの TBC。ラインごとに水平同期の後縁を測ってずれを戻す。2 トラックの画を合わせるのに要る。",
  "wvhs.tbc_range_us": "TBC のラインメモリの余裕。これを超えたずれは残る。",
  "wvhs.cal": "垂直ブランキングの CAL 信号でトラックごとの利得・オフセットを測って合わせる。",
  "wvhs.doc": "エンベロープ検出で RF が落ちた区間を補う。輝度は上下の行 (相手のトラック)、色差は 2 行上から。トラックがまるごと読めないときは相手のトラックだけで画を作る。",
  "wvhs.show_blanking": "垂直ブランキングの DATA ライン (128 ビット NRZ のタイムコード) を画像の上端に 1 行だけ出す。実機のモニタで帰線のデータが見えている状態。DATA は白を 1、黒を 0 とし、8 ビットごとの刻みとフレーム番号を送る (ビットレートと位置は仮定)。上端の 1 行だけが置き換わり、残りの画は変わらない。",
  // 映像入力の配置
  "source.fit": "カメラ・動画ファイル・ウィンドウキャプチャを画面に合わせる方法。「引き伸ばし」は縦横比を無視して画面いっぱいにし、「アスペクト比を保つ」は元の縦横比のまま収めて余白を帯にし、「切り落として画面を覆う」は元の縦横比のまま画面いっぱいにして、はみ出す部分 (16:9 の映像を 4:3 に映すなら左右) を捨て、「オリジナルサイズ」は元の画素数のまま置いてはみ出す部分を中央で切り取る (小さいときは帯で囲む)。変えると開いている入力を開き直す (動画は今の位置から)。",
  // 画像入力
  "image.fit": "画像を画面 (4:3) に合わせる方法。「オリジナルサイズ」は画像の画素数を保ち、画面より大きい部分は位置・パンで見る。「ドットクロック同期」は 1 画素を 4fsc の整数サンプル × 整数ラインに補間せず置き (640 幅 → 1 サンプル、320 幅 → 2 サンプル)、横位置を副搬送波の周期に揃える。CGA・Apple II の画面のアーティファクトカラー用。",
  dubs:
    "テープの再生信号をそのまま (コンポジットのまま) 次のデッキで録画・再生することを繰り返す。0 で通常 (1 世代)。ダビングごとに乱数が変わるのでドロップアウトや揺れは毎回違い、同期・バースト・解像度・色の劣化が積み重なる。デジタル記録 (DV) では効果がない。",
  ntsc_228:
    "NTSC の 1 ラインを 227.5 周期ではなく 228 周期 (912 サンプル) にする。CGA・Apple II などのコンピュータの出力と同じ非標準ライン。" +
    "副搬送波の位相がラインごとに反転しないので、画素の縞によるアーティファクトカラーが全ラインで同じ色になる。" +
    "くし形・3 次元 Y/C 分離では色が消える (実機のくし形フィルタ付きテレビと同じ) のでトラップ (ノッチ) で見る。",
  "image.pixel_phase":
    "ドットクロック同期の配置で画像を右にずらすサンプル数。副搬送波との位相が 90° ずつ変わり、アーティファクトカラーの色相が変わる。",
  "image.zoom": "配置した大きさからの拡大率。",
  "image.pan_x": "表示位置。-1 で左端、1 で右端が見える (画像が画面より小さいときは画像が左右に寄る)。",
  "image.pan_y": "表示位置。-1 で上端、1 で下端が見える。",
  "image.speed_x": "横方向にカメラを振る速さ (1 秒に動く画面幅)。端で折り返す。動きでくし形 Y/C 分離・残像・圧縮の劣化が見える。",
  "image.speed_y": "縦方向にカメラを振る速さ (1 秒に動く画面高さ)。端で折り返す。",
  "image.exposure_ev": "OpenEXR などの HDR 画像 (シーンリニア) に掛ける露出。8 bit の画像には効かない。白を超える光は撮像管カメラでコメットテールなどになる。",
  // 入力の画質調整
  "input.enabled": "入力映像の画質調整を有効にする。撮像管カメラの有無に関わらず、パイプラインの先頭ですべての映像に掛かる。",
  "input.blur_px": "レンズや光学ローパスフィルタによるぼけ (ガウスの σ)。家庭用ビデオカメラの甘い解像感。",
  "input.sharpness": "輝度の輪郭強調 (アンシャープマスク)。上げると輪郭の両側に白・黒の縁 (ハロー) が出る。負の値で細部を削る。",
  "input.sharpness_radius_px": "輪郭強調で見る範囲。大きいほどハローが太く、昔のカメラらしいにじんだ縁になる。",
  "input.sharpness_vertical": "輪郭強調の異方性。0 で横方向だけ (縦の線の縁にだけハローが出る。1H 遅延線の垂直補正がない家庭用機)、1 で縦横同じ。間は縦方向の強調が線形に強まる。",
  "input.sharpness_coring": "これより小さい細部は強調しない。雑音が強調でざらつくのを抑える。",
  "input.sharpness_limit": "輪郭強調で足す明るさの上限。0 で無制限。",
  "input.brightness": "明るさ (全体に足す量)。",
  "input.contrast": "中間の明るさを中心にした階調の傾き。",
  "input.gamma": "中間調の明るさ。1 より大きいと明るく、小さいと暗く沈む。",
  "input.saturation": "色の濃さ。",
  "input.hue_deg": "色相の回転。",
  "input.color_temp": "ホワイトバランスのずれ。負で青っぽく (蛍光灯・日陰)、正で赤っぽく (白熱灯) なる。明るさは保つ。",
  "input.tint": "色かぶり。負で緑、正でマゼンタに寄る。",
  // 撮像管カメラ
  "camera.enabled": "入力映像を撮像管カメラで撮影した映像にする。テープ・OSD の焼き込みより前に入る。",
  "camera.exposure_ev": "アイリスによる露出。上げると白を超えるハイライトが増え、コメットテールや焼き付きが起きやすい。",
  "camera.crosstalk": "色分解プリズムの分光特性の裾による隣の色の漏れ込み。色が浅くなる。",
  "camera.flare": "レンズ・プリズム内の散乱光が画面全体にかぶる量。暗部が浮き、赤管は特に多く暗部の色が赤に転ぶ。",
  "camera.registration_px": "RGB 3 管の像の重ね合わせのずれ。G 管を基準に R/B がずれて輪郭に色がにじむ。画面端ほど大きくなる。",
  "camera.shading": "画面周辺の感度低下と、管ごとに異なる傾き (色むら)。",
  "camera.resolution_px": "レンズ・ターゲット・電子ビームのスポット径によるぼけ。",
  "camera.target_gamma": "光導電ターゲットの光電変換特性。ビジコン ≒ 0.65、プランビコン ≒ 0.95、サチコン ≒ 1.0。ガンマ補正と組み合わせて全体の階調が決まる。",
  "camera.dark_current": "光がなくても流れる電流。オートブラックで平均は差し引かれるが、むらや白きずが残る。",
  "camera.capacitive_lag": "ビームが 1 回で電荷を読み切れないことによる残像。暗い部分ほど尾を引く。",
  "camera.photo_lag": "光導電体のトラップによる遅い残像の割合。動く被写体が尾を引き、消えるまで時間がかかる。",
  "camera.photo_lag_fields": "光導電性残像の減衰の時定数 (立ち上がりはこの半分)。60 で約 1 秒。",
  "camera.bias_light": "ターゲットに一様な光を当てて暗部の残像を減らす (バイアス光)。黒レベルは差し引かれる。",
  "camera.beam_current": "1 回の走査で読み出せる電荷の上限 (白レベル比)。これを超える明るい部分は読み残され、動くと彗星のような尾 (コメットテール) を引く。",
  "camera.target_saturation": "ターゲットに溜められる電荷の上限。大きいほど強いハイライトの尾が長くなる。",
  "camera.comet_release": "ビーム電流を超えて読み残した分を、次の読み出しで取り出す割合。小さいほどコメットテールが長く尾を引き、大きいほど早く消える。",
  "camera.act": "ACT 管: 帰線期間に過大な電荷を放電してコメットテールを短くする。",
  "camera.act_level": "ACT が放電を始める電荷のレベル。",
  "camera.hysteresis": "ターゲットのヒステリシス。明→暗と暗→明で残る値が異なり、動いた後に薄い像が残る。",
  "camera.hysteresis_fields": "ヒステリシスの残りが解ける時定数。",
  "camera.burn_rate": "明るい部分の感度が落ちて像が焼き付く速さ。カメラを動かすと前の像が暗く残る。",
  "camera.burn_recovery": "焼き付きが回復する速さ。",
  "camera.burn_limit": "焼き付きで落ちる感度の上限。小さいほど焼き付きが薄い。0 で焼き付きなし。",
  "camera.blemishes": "ターゲットのしみ (黒い点) と白きず。管ごとに別の場所に出るので色が付く。",
  "camera.amp_drive": "初段の真空管プリアンプの非線形性の強さ。0 で線形。",
  "camera.amp_asymmetry": "正側と負側の飽和の非対称性。正で明部、負で暗部がより圧縮される (偶数次ひずみ)。",
  "camera.noise_pct": "プリアンプの雑音。入力容量のため高域ほど大きい (三角雑音)。ガンマ補正で暗部ほど目立つ。",
  "camera.mismatch": "RGB 3 本の撮像管の特性のばらつき。γ・感度・残像・暗電流・ビーム電流などが管ごとにずれ、残像や暗部に色が付く。",
  "camera.aging": "撮像管の劣化をまとめて進める。感度とビーム電流の低下、残像・焼き付き・暗電流・しみ・雑音・ばらつきの増加。",
  "camera.aperture": "輪郭補償 (アパーチャ補正)。撮像管の解像度不足を電気的に補う。上げると輪郭に縁取りが出る。",
  "camera.knee": "ハイライト圧縮 (ニー) を始めるレベル。",
  "camera.knee_slope": "ニーより上の傾き。小さいほどハイライトが強く圧縮される。",
  "camera.white_clip": "ホワイトクリップのレベル。",
  "camera.camera_gamma": "カメラのガンマ補正。ターゲット γ × ガンマ補正 ≒ 0.45 で元の階調になる。",

  // OSD
  "timecode.enabled": "タイムコードを画面に出す。普通はデッキの出力に重ね、再生信号に VITC があればその値を読む (VBI の VITC が記録する。初期値はオン)。VITC がなく LaserDisc のコードがあれば、その番号をタイムコードに変換する。どちらもない、または雑音で読めないときは動画の再生位置から作り、ソニーのベータカムのデッキのように、書式の {tcr} を T*R と表示する。OSD の表示がオフでも使える。",
  "timecode.burn": "録画する映像に文字を焼き込む。文字もテープの劣化を受け、早送り・巻き戻しではノイズバーを境に別のフレームの文字に変わる。値は VITC を読まず、動画の再生位置から直接作る。オフなら再生後のデッキの出力に重ねる。",
  "timecode.format": "表示する文。{tcr} は TCR (VITC を読めないときは T*R)、{tc} は 00:00:00;00 の形、{hh} {mm} {ss} {ff} は時・分・秒・フレーム、{frame} は通しのフレーム数、{field} はフィールド (1 / 2)、{field:*} はスチルの第 2 フィールドだけ * (ベータカムのデッキの表記)。{hh:1} でゼロ埋めなし、{frame:6} で 6 桁にそろえる。{ld} は LaserDisc のピクチャ番号 (CAV) か時:分:秒.フレーム (CLV)、{chapter} はチャプタ (読めなければ -)。LaserDisc の {tc} は、最初の絵を開始値として変換した値。例: {tcr}.{tc}{field:*}、{hh:1}時{mm}分{ss}秒。",
  "timecode.drop_frame": "NTSC の 29.97 fps を実時間に合わせるため、毎分 (10 分ごとを除く) の先頭の番号 00 と 01 を飛ばす。オフなら番号を飛ばさず、1 時間で約 3.6 秒遅れる。PAL では効かない。VITC と OSD の要素の値にも効く。",
  "timecode.start": "先頭のフレームの値。時:分:秒:フレームの順に書く。例: 01:00:00:00。VITC と OSD の要素の値にも効く。",
  "timecode.margin_x": "画面の左右の端から文字の枠までの距離。中央に置くときは使わない。",
  "timecode.margin_y": "画面の上下の端から文字の枠までの距離。",
  "timecode.position": "タイムコードを出す場所。",
  "timecode.background": "文字の後ろを黒い帯にする。オフなら縁取りだけ。",
  "deck.enabled": "一時停止をテープのスチル再生にし、早送り・巻き戻しを使えるようにする。オフなら普通の一時停止。",
  "deck.heads": "スチルの画質が変わる。標準 2 ヘッドは片方のフィールドがトラックを外れてノイズが出る。幅広 2 ヘッドはノイズの少ない位置に合わせて止まり、両フィールドの画を出す。4 ヘッドは同じアジマスのヘッドで 1 本のトラックを読む。",
  "deck.digital_still":
    "再生中の映像をデッキのメモリに溜めておき、一時停止ではその絵を出す。止まったテープのノイズバーは出ず、溜めた瞬間のテープのノイズが動かずに残る。\n" +
    "フィールドスチル: 1 フィールドだけを使う。縦の解像度は半分になるが、動きのある場面でもぶれない。\n" +
    "フレームスチル: 2 フィールドを使う。縦の解像度は落ちないが、動いているものは細かく揺れる。\n" +
    "早送り・巻き戻しやシークの後は、テープが止まってから溜め直す。止めているあいだにテープの設定を変えても、止めた絵には掛からない。",
  "deck.still_bits": "メモリに入れるときの階調。80 年代の資料では 6 か 8 ビット。少ないほど、なだらかな部分に段が見える。0 なら量子化しない。",
  "deck.tape_speed": "隣り合うトラックの水平同期のずれ (SP 1.5H、LP 0.75H、EP 0.5H) が変わり、サーチ中の画面の継ぎ目の段差とドラムの補正量が変わる。遅いほどトラックが細く、輝度と色のノイズが増える (LP 6 dB、EP 9.5 dB)。\n" +
    "選ぶと、輝度・クロマの帯域、色の位相ノイズ、ドロップアウト、ジッタ、ヘッド切替の位置、音声のテープ速度・ヒス・ワウ・フラッタも、その速度の値に合わせ直す (カスタムのフォーマットでは、映像の帯域・色の位相ノイズ・ドロップアウトは変えない)。",
  "deck.search_speed": "通常再生の何倍で送るか。N 倍の早送りでは 1 フィールドに N−1 本、巻き戻しでは N+1 本のトラックを横切り、その半分の本数のノイズバーが出る。偶数倍ではフィールドごとにノイズバーが入れ替わる。",
  "deck.servo": "キャプスタンは CTL パルスに位相を合わせるのでノイズバーが止まる。リールは速さだけを合わせるのでノイズバーが流れる。",
  "deck.tracking": "再生ヘッドとトラックの位置関係をずらす。サーチとスチルのノイズの位置が動き、通常再生では外すほど画面の端からノイズが広がる。",
  "deck.tracking_shift": "動画の読み込み・シーク・早送り・巻き戻し・停止の後に再生すると、トラッキングがこの量を上限にランダムにずれる。0 ならずれない。一時停止からの再開ではずれない。",
  "deck.auto_tracking": "ずれたトラッキングを自動で合わせ直す。少し動かしては RF の強さを測って良いほうへ進むので、最初に逆へ動いて画が悪くなることもある。オフなら「トラッキング調整」で合わせるまでずれたまま。",
  "deck.auto_tracking_s": "大きくずれたところから合い終わるまでのおよその時間。",
  "deck.blue_back": "停止ボタンを押したとき、青一色の画面を出す。オフなら黒。",
  "deck.pseudo_vsync": "ヘッド切替から作った垂直同期を差し込む。切ると、ノイズバーが垂直同期に掛かったとき画面が流れる。",
  "deck.accel_ms": "停止から通常の 9 倍まで加速するのにかかる時間。",
  "osd.enabled": "デッキやカメラの画面表示 (PLAY、カウンタ、日付など) を重ねる。",
  "osd.mode":
    "ダイレクト: すべての映像処理の後で画面に重ねる (文字はテープや受像機の劣化を受けない)。\n" +
    "キャプチャ段のみ: アナログ映像処理後、キャプチャ処理の直前に重ねる。キャプチャ処理が有効なとき表示され、キャプチャ由来の劣化を受ける。\n" +
    "デッキ出力に重畳: テープ再生・TBC 後のコンポジット信号に同期して文字をミックスする。文字自体はテープ処理を受けず、後段の RF・復調処理を受ける。TBC に残る同期ジッターでは位置が揺れる。\n" +
    "テープに焼き込み: 録画時に記録された文字 (カメラの日付など)。テープの劣化を一緒に受ける。\n" +
    "LaserDisc・CED・DVD-Video・Video CD・MUSE・W-VHS の経路では、テープに焼き込みは符号化する前の映像に焼き込み、ほかは復号した後の映像に重ねる。",
  "osd.markup": "表示内容のマークアップ。書式はグループ上部の説明を参照。",
  "osd.scale": "既定の文字サイズ。1 = 1 ドットが 2×2 画素。<size=> タグで部分的に変更できる。",
  "osd.width": "文字の幅の倍率。2 で横倍角。<width=> タグで部分的に変えられ、その値はこの倍率に掛かる。",
  "osd.height": "文字の高さの倍率。2 で縦倍角。<height=> タグで部分的に変えられ、その値はこの倍率に掛かる。",
  "osd.letter_spacing": "字と字の間に足す幅。16 で全角 1 字ぶん空く。負の値で詰まる。<spacing=> タグで部分的に変更できる。",
  "osd.line_spacing": "行と行の間に足す高さ。16 で 1 字ぶん空く。負の値で詰まる。<leading=> タグで部分的に変更できる。",
  "osd.opacity": "OSD 全体の不透明度。0 で透明、1 で不透明。",
  "osd.font":
    "表示に使うフォント。内蔵の書体か、フォントファイル (.ttf / .otf / .ttc) を選ぶ。\n" +
    "RARVS OSD: 英数字と記号、一部の漢字。jiskan16 / jiskan24: JIS 第一・第二水準の漢字とかな。漢字 ROM を積んだデッキ風になる。\n" +
    "RARVS OSD Modern: Liberation Mono と Noto Sans JP を合成した、なめらかな書体。半角と全角の幅は 3:5 で、1:2 の版もある。\n" +
    "例: C:\\Windows\\Fonts\\msgothic.ttc (日本語も表示できる)。フォントにない文字は内蔵フォントで代用する。",
  "osd.font_index": ".ttc (フォントコレクション) の中のどのフォントを使うか。msgothic.ttc なら 0 = MS ゴシック、2 = MS P ゴシック。",
  "osd.font_dots":
    "外部フォントを 1 文字の高さあたり何ドットで描くか。16 で漢字 ROM 風のドット文字になる。0 はなめらかに描く。内蔵のドットフォントは 16 ドット。",
  "osd.smoothing":
    "ドット表示の斜めの角を滑らかにする方式。外部フォントをドットで描くときと、jiskan16 / jiskan24 に効く。\n" +
    "SAA5050: テレテキストの文字発生器の方式。斜めの角を半ドットで埋める。\n" +
    "EPX (Scale2x / 3x): 色を混ぜずに段差を細かくする。角は丸くなる。\n" +
    "MMPX: EPX の改良。直角を保ったまま斜めを滑らかにする。色は混ざらない。\n" +
    "OmniScale: HQnx の改良。曲線と斜めをアンチエイリアスする。",
  "osd.smoothing_scale": "角を補間するときに 1 ドットを縦横いくつに分けるか。SAA5050 は 2 倍で固定。EPX は 2・3・4・6 倍、MMPX は 2・4 倍のうち、指定以下でいちばん近いものを使う。",
  "osd.start_datetime": "{date} {time} などの起点となる日時 (YYYY-MM-DD HH:MM:SS)。再生時間に合わせて進む。",

  // テープ: 輝度
  "tape.enabled": "オフにするとテープを通さず、放送をそのまま受像した映像になる。",
  "tape.luma_bw_mhz": "輝度の記録帯域。小さいほど映像がぼやける。VHS SP ≒ 3.0 MHz、3倍モードはさらに狭い。",
  "tape.luma_noise_ire": "FM 復調で生じる輝度ノイズの量。ザラザラした粒状ノイズになる。形が「FM の復調」なら、VHS では 2 で市販の SP テープ 1 本の実測と同じになる。",
  "tape.luma_noise_shape": "輝度ノイズの周波数の形。FM の復調は、高い周波数ほど強い実際の VHS の形で、粒が細かい。平坦は以前のモデルで、低い周波数が多く、横に太い粒になる。",
  "tape.modulation_noise": "テープ表面の粗さで間隔が揺れて出る雑音の量。横に伸びた弱いむらになり、白いところほど強く、色の濃さも揺れる。1 で市販の VHS テープ 1 本の実測と同じになる。",
  "tape.emphasis_db": "記録時に高域を持ち上げる量。大きいほど輪郭のオーバーシュートやクリップが起きやすい。",
  "tape.emphasis_mhz": "エンファシスが効き始める周波数。",
  "tape.nonlinear_emphasis": "長時間モードの画質を補う回路。小さい振幅の高域ほど強く記録し、再生で戻すので、平らな部分の輝度ノイズが減る。自動では、規格どおり VHS の EP・LP で録画したときだけ働く。",
  "tape.white_clip_ire": "エンファシス後の信号を切り詰めるレベル。低いほど明るい輪郭の白が潰れる。",
  "tape.bearding_threshold_ire": "FM 過変調で白が黒く反転 (ベアディング) し始めるレベル。低いほど起きやすい。",
  "tape.bearding_strength": "ベアディング (明るい輪郭の右側に出る黒い筋) の強さ。",
  "tape.sharpness_db": "再生時の輪郭強調。負で甘く、正でシャープ (リンギングが目立つ)。",
  "tape.luma_eq.enabled": "再生した輝度信号にパラメトリック EQ を掛ける。デッキごとの画質回路の違いを作る。1〜2 MHz を持ち上げると輪郭が太く縁取られ、ダビングを重ねるほど強まる。",
  "tape.luma_eq.bands": "点をドラッグして周波数と利得を決める (矢印キーでも動く。PageUp / PageDown で Q、Shift で細かく)。点のダブルクリックで既定値に戻る。線は「再生ピーキング」も含めた特性。",

  // テープ: 色
  "tape.chroma_bw_khz": "低域変換された色信号の帯域。小さいほど色がにじむ。VHS は約 500 kHz。",
  "tape.chroma_noise_ire": "色信号の振幅ノイズ (rms)。色ムラ・色の粒状ノイズになる。",
  "tape.chroma_phase_noise_deg": "再生時の色位相の揺らぎ (rms)。ラインごとに色相がぶれる。",
  "tape.chroma_lock_error_hz": "ノイズ帯などでバーストが読めないあいだ、色の位相がこの速さでずれていく。大きいほど帯の下で色相が大きく回り、符号で向きが変わる。0 で無効。",
  "tape.chroma_lock_lines": "ノイズ帯を抜けてから色相が元に戻るまでの時定数。大きいほど帯の下に色の狂いが長く残る。",
  "tape.chroma_crosstalk": "隣のトラックから漏れる色の量。1 でトラックの幅と記録の波長から計算した量になり、録画速度が遅いほど、トラッキングがずれるほど大きい。色の境目や、くし形をオフにした画面に 1 ラインおきの縞が出る。",
  "tape.chroma_comb": "隣のトラックから漏れた色を、前のラインとの平均で打ち消すデッキの回路。色が縦ににじみ、ダビングのたびに色が下へずれる。",
  "tape.chroma_delay_samples": "VCR の Y/C 遅延の整合のあとに残る、輝度に対する色の位置ずれ (1 サンプル ≒ 70 ns)。正で色が右にずれる。",
  "tape.magnetic_model":
    "磁性体の伝達特性。tanh は記録レベルが大きいと磁化が飽和する: " +
    "強い色が頭打ちになり、FM の搬送波と色の相互変調で鮮やかな色の部分に輝度のモアレが出て、" +
    "リニア音声は大きい音が潰れる (テープコンプレッション)。Jiles–Atherton は磁化の履歴 (ヒステリシス) を持つ物理モデルで、" +
    "テープの種類・FM の記録磁界・音声の交流バイアスで飽和の仕方が決まる。線形は飽和なし。",
  "tape.saturation_ire": "低域変換クロマの磁気飽和が始まる色の振幅。小さいほど鮮やかな色が早く潰れる (tanh のみ。J-A では色の記録レベルと FM の記録磁界で決まる)。",
  "tape.rf_saturation":
    "FM 輝度の RF (搬送波の振幅 = 1) の飽和レベル。小さいほど搬送波と色の相互変調が強くなり、" +
    "鮮やかな色の部分に細かいモアレが出る (tanh のみ)。",
  "tape.magnetic_media":
    "テープの磁性体 (J-A の係数)。コバルト酸化鉄は VHS・ベータの標準テープ (角形比 0.85)、高保磁力コバルトは S-VHS (0.9)、" +
    "メタルは 8mm・Hi8 (0.92)。角張ったループほど記録磁界が保磁力を超えたところで急に飽和する。音声用酸化鉄は論文の係数 (角形比 0.26 の丸いループ)。",
  "tape.rf_drive_hc":
    "FM 搬送波を記録する磁界の振幅 (保磁力 Hc の倍数)。2 で再生 RF が基準の大きさ。小さいと磁化しきれず RF が弱くノイズが増え、" +
    "大きいと飽和して搬送波と色の相互変調 (鮮やかな色の部分の輝度のモアレ) が増える。搬送波は色のバイアスでもあるので、" +
    "大きいほど色は直線的に記録される。",
  "tape.ja_solver":
    "FM 輝度の RF で J-A を解く方法。表引きは磁界の折り返し点ごとに前もって細かく解いた磁化の曲線を引く (厳密解との差は 1% 未満で、10 倍以上速い)。" +
    "厳密は 1 サンプルずつ RK4 で積分する (遅い)。色と音声はどちらでも同じ表を使う。",
  "tape.ja_oversample":
    "FM 輝度の記録 (変調と J-A) を計算するレートの倍率。低いと飽和した搬送波の高調波が折り返し、輝度が細かく揺れる " +
    "(平坦な画で 4 倍は 1〜2 IRE、8 倍は 0.2〜0.4 IRE。既定の RF ノイズ 7 IRE ほどに比べれば小さいが、ノイズを絞ると見える)。" +
    "高いほど遅い (8 倍は 4 倍の約 1.6 倍、16 倍は約 3 倍の時間)。",

  // テープ: ドロップアウト
  "tape.dropout_rate": "1 ラインあたりのドロップアウト (磁性体の欠落による白や黒の横筋) の発生確率。",
  "tape.dropout_length":
    "ドロップアウト 1 回の平均の長さ (NTSC の 1 ラインは 910)。テープ上の傷の大きさなので、長くするとトラックの幅を超え、" +
    "次のフィールドでも少し下に同じ傷が出る。ラインの終わりを超えたぶんは次のラインの頭へ続く。",
  "tape.dropout_depth_um":
    "ドロップアウトでテープがヘッドから浮く量の目安 (傷・ゴミ・磁性体の欠け)。損失は搬送波の高い白ほど大きいので、" +
    "浅いものは白い部分だけがざらつき・黒い筋になり、深いものは RF が消えて DOC か砂嵐になる。色も浮きのぶん薄くなる。",
  "tape.dropout_compensation": "RF の落ち込みが検出レベルを超えたところを 1 ライン前の映像で埋める (DOC)。オフだと白い筋・砂嵐がそのまま出る。",
  "tape.doc_threshold_db": "DOC がドロップアウトとみなす RF レベルの低下 (中心搬送波で)。大きくすると浅いドロップアウトは補償されずにそのまま見える。",
  "tape.doc_delay_samples": "ドロップアウトが始まってから DOC が埋め始めるまでの遅れ。そのあいだは砂嵐が見えるので、欠落の左端に短い点が残る。",
  "tape.doc_hold_samples": "RF が戻ってから DOC が埋めるのをやめるまでの遅れ。欠落の右側まで前のラインの映像が続く。",
  "tape.doc_max_lines": "DOC が前のラインで続けて埋める長さの上限。これより長い欠落は、途中から砂嵐か灰色になる。0 で上限なし。",
  "tape.doc_noise_bars":
    "トラッキングのずれや、早送り・巻き戻し・一時停止で出るノイズバーも、RF の低下から検出して補償する (業務用デッキの動作)。" +
    "最後に読めたラインがバーの中で縦に伸び、上限を超えたところから砂嵐か灰色になる。",
  "tape.doc_gray": "前のラインで埋められないところ (上限を超えた欠落、画面の上端から始まるノイズバー) を、砂嵐の代わりに灰色で埋める。",
  "tape.doc_gray_ire": "埋める灰色の明るさ。",

  // テープ: 傷み
  "tape.crease_rate": "テープのしわ・折れ目が現れる頻度。画面を帯状のノイズが流れる。しわの山でテープがヘッドから浮く (スペーシング) ので、搬送波の高い白い部分から崩れる。",
  "tape.crease_fields": "しわ 1 回が画面に現れ続ける長さ (フィールド数、60 で約 1 秒)。",
  "tape.scratch_rate": "テープの走行方向に走る縦傷が現れる頻度。どのトラックでも同じ高さを横切るので、画面の同じ高さに短い横筋がちらつきながら出続ける。深さは「テープの浮き」に従う。",
  "tape.scratch_fields": "縦傷 1 本が画面に現れ続ける長さ (フィールド数、60 で約 1 秒)。",
  "tape.head_clog_rate": "ヘッドの目詰まりが起きる頻度。画面全体が一瞬砂嵐に埋もれる。ギャップに付いた汚れの厚みがスペーシングになり、搬送波の高いフォーマット・書き込み速度の遅いフォーマットほどひどい。",

  // 走行系
  "transport.jitter_samples": "ラインごとの時間軸の揺れ (rms)。縦線がギザギザに揺れる。",
  "transport.jitter_correlation": "ジッタの隣接ライン間の相関。1 に近いほどゆっくりうねる揺れになる。",
  "transport.wow_samples": "周期的な時間軸の揺れの振幅。画面全体が左右にゆらゆら揺れる。",
  "transport.wow_hz": "ワウフラッタの揺れの周波数。",
  "transport.friction_diff": "録画時と再生時の、ドラムとテープの摩擦係数の差。画面の上端と下端に対して中ほどが横へ弓なりにずれる。0 で無効。",
  "transport.head_entry_samples": "片方のヘッドだけ、走査の始まり (画面の上) で映像が横へずれる量。約 35 ラインの時定数で戻る。1 フィールドおきに出るので、画面の上が細かく揺れて見える。",
  "transport.head_switch_lines": "画面の下端から何ライン上でヘッドが切り替わるか。切替はそのラインの途中で起きる。",
  "transport.head_switch_offset":
    "ヘッドが切り替わったときに映像が横へ飛ぶ量。負で左、正で右。テープの伸びや張力の違いで起き、毎回同じ向きに飛ぶ。" +
    "TBC を通しても、次の同期に合うまでのラインはずれて残る。",
  "transport.head_switch_alternate": "2 本のヘッドの取付位置のずれ。フィールドごとに逆の向きへ飛ぶ。",
  "transport.head_switch_jitter": "ヘッド切替で飛ぶ量のフィールドごとのばらつき (rms)。0 で毎回同じ量になる。",
  "transport.head_switch_noise": "ヘッドが切り替わった瞬間に出る短い筋の量。1 で FM の位相の飛びから計算したとおりになる。",
  "transport.skew_samples": "テープ張力の誤差による画面上部の曲がり (フラッギング)。",
  "transport.tracking_error": "トラッキングのずれ。大きいほどノイズバーが太く濃くなる。",
  "transport.tracking_speed": "ノイズバーが画面を移動する速さ。負で上向き。",
  "transport.vertical_jitter": "画面全体の上下の揺れ (rms)。安物デッキの V ジッタ。",

  // TBC
  "tbc.enabled": "再生機のタイムベースコレクタ。ジッタ・ワウフラッタ・スキュー・ヘッド切替の曲がりを取り除く。" +
    "ヘッドが切り替わったラインと、次の同期に合うまでのラインは、ずれたまま画面の下端に残る。",
  "tbc.window_samples": "補正できる時間軸のずれ (ラインメモリの余裕)。超えた分はそのまま残る。",
  "tbc.gate_samples":
    "前のラインの同期位置からこの範囲だけで次の同期を探す。狭いと急なずれ (ノイズバーなど) で同期を見失い、" +
    "前のラインの補正量のままになってラインがずれる。",
  "tbc.reacquire_lines": "同期を見失ってから探す範囲を広げて捕まえ直すまでのライン数。大きいほどずれたラインが長く続く。",
  "tbc.loop_gain": "同期のずれに 1 ラインでどれだけ追いつくか。1 ですぐ合わせ、小さいほど何ラインもかけて戻る。",
  "tbc.error_rate": "ノイズで同期を誤検出する確率 (1 ラインあたり)。誤った位置が基準になるので、数ライン続けて横に飛ぶ。",
  "tbc.residual_samples": "補正後に残る書き込みクロックの揺れ (rms)。",
  "tbc.bits": "ラインメモリの A/D 変換のビット数。小さいほど階調が粗くなる。0 で量子化しない。",
  "tbc.regenerate_sync":
    "同期・ブランキングを作り直して出力する。TBC が誤ったずれは受像機の AFC でももう直らない。" +
    "オフだと元の同期をそのまま通す (受像機の AFC が TBC の誤りを一部打ち消す)。",

  // AV ケーブル
  "cable.enabled": "シールドの弱いケーブルや、つないだ機器のグラウンドから入るノイズを、受像機の入力の手前で加える。同期やバーストにも乗るので、強くすると画面の揺れや色の乱れも起きる。",
  "cable.noise_ire": "広い帯域の細かいザラつきの量 (rms)。芯線ごとに別々の雑音が乗るので、S 映像では C、コンポーネントでは色差にも独立に入る。",
  "cable.hum_ire":
    "グラウンドループによる電源ハムの振幅。明暗の帯が画面をゆっくり流れる。コンポーネントでは色差にも同じ波形が乗って色も付く。S 映像の C には乗らない。",
  "cable.mains_hz": "電源周波数 (東日本 50 Hz、西日本 60 Hz)。フィールド周波数との差で帯の流れる速さが決まる。NTSC で 60 Hz ならごくゆっくり、50 Hz なら速く流れる。",
  "cable.interference_ire": "無線機やスイッチング電源から拾う正弦波の強さ。斜めの縞になる。",
  "cable.interference_mhz": "妨害波の周波数。高いほど縞が細かい。コンポジットでは色副搬送波 (NTSC 3.58 MHz、PAL 4.43 MHz) に近いと色の縞に化ける。",
  "cable.impulse_ire": "モーターやスイッチの火花が入れる短いパルスの最大の振幅。白や黒の短い横線になる。",
  "cable.impulse_rate": "パルスの平均の頻度。1 フィールドは約 1/60 秒 (PAL は 1/50 秒)。",

  // RF
  "rf.enabled": "電波や RF 接続 (アンテナ端子) をチューナで受けた状態にする。どこで受けるかは「経路」で選ぶ。",
  "rf.placement":
    "デッキ → テレビ: 再生したデッキの RF 出力をテレビで受ける (テープの劣化の後に乗る)。\n" +
    "放送受信 → 録画: 電波で受けた放送を録画した状態 (スノーやゴーストもテープに記録され、テープの劣化を一緒に受ける)。\n" +
    "両方: 放送を録画したテープを RF 接続で見る。2 回の雑音は独立。",
  "rf.snow_ire": "受信ノイズ (スノー) の量。電波が弱いときの砂嵐。",
  "rf.ghost_gain": "反射波によるゴースト (二重像) の強さ。負にすると反転ゴースト。",
  "rf.ghost_delay_us": "ゴーストの遅れ。大きいほど二重像が右に離れる。",
  "rf.interference_ire": "ビート妨害 (斜めの縞模様) の強さ。",
  "rf.interference_mhz": "ビート妨害の周波数。縞の細かさ・角度が変わる。",
  "rf.sound_beat": "音声搬送波が映像に漏れる量。920 kHz ビートや音声に連動する縞が出る。",
  "rf.agc_enabled":
    "受信レベルの変化とチューナの AGC (自動利得制御) を模擬する。信号を負変調の包絡線に直して利得をかけ、包絡線検波してブランキングでクランプする。" +
    "スノー・ビート妨害は受信機の入口で一定なので、電波が弱いほど (AGC が利得を上げるほど) 相対的に増える。",
  "rf.agc_mode":
    "キード: 同期先端の振幅を測る。絵柄に左右されない。\n" +
    "ピーク: 包絡線の最大値を追う (速く下げ、ゆっくり戻す)。スノーのピークで利得が下がり画面が白っぽくなる。\n" +
    "平均値: 包絡線の平均を測る。負変調なので暗い場面で利得が下がってコントラストが落ち、明るい場面で上がって白飛びする。\n" +
    "固定利得: AGC なし。受信レベルの変化がそのままコントラスト・同期の深さに出る。",
  "rf.signal_db": "受信レベル (標準からの差)。下げると AGC が利得を上げ、スノー・妨害が強まる。範囲を超えるとコントラストが落ち、同期が浅くなって画面が流れる。上げすぎるとフロントエンドが飽和する。",
  "rf.agc_time_ms": "AGC が受信レベルの変化に追いつく速さ。遅いとフラッターで明るさが揺れ、速すぎる平均値 AGC は画面の上下で明るさが波打つ。",
  "rf.agc_range_db": "AGC が利得を変えられる幅 (±)。これを超える弱電界・強電界は補正しきれない。",
  "rf.agc_offset_db": "AGC の基準のずれ。+ でコントラスト過大 (白飛び・同期が深い)、- でコントラスト不足 (同期が浅く外れやすい)。",
  "rf.overload_db": "チューナの入口が歪み始める受信レベル。受信レベルがこれを超えると同期先端・黒側が潰れ、同期が不安定になる。",
  "rf.flutter_db": "飛行機の反射などで受信レベルが周期的に揺れる深さ (フラッター)。AGC が追いつかないと明るさ・スノーが脈打つ。",
  "rf.flutter_hz": "フラッターの周波数。飛行機の通過に合わせてゆっくり変わる。",

  // エンコーダ
  standard:
    "テレビ方式。NTSC は位相の誤差がそのまま色相のずれになる。PAL は V 成分をラインごとに反転して送るので、" +
    "受像機の遅延線で上下のラインを平均すると位相の誤差が打ち消され、色相ではなく彩度の低下になる。",
  "encoder.luma_bw_mhz": "送出側の輝度帯域。NTSC 放送は 4.2 MHz、PAL-B/G は 5 MHz。",
  "encoder.uv_bw_mhz": "PAL の U/V 信号の帯域。規格は 1.3 MHz。NTSC では使わない。",
  "encoder.i_bw_mhz": "I 信号 (橙〜青緑方向の色差) の帯域。NTSC 規格は 1.3 MHz。",
  "encoder.q_bw_mhz": "Q 信号 (紫〜黄緑方向の色差) の帯域。NTSC 規格は 0.6 MHz。",
  "encoder.chroma_gain": "送出時の色信号の振幅倍率。大きいとテープでの色飽和が起きやすい。",
  "encoder.burst_level_pct":
    "カラーバーストの振幅 (100% = 規格の 40 IRE p-p / 300 mV p-p)。受像機の ACC はバーストを基準に色の濃さを合わせるので、" +
    "大きくすると色が薄く、小さくすると濃くなる (ACC を切ると色の濃さは変わらない)。0 にするとカラーキラーが働けば白黒になる。" +
    "CGA などのコンピュータはバーストを色信号と同じ回路で作るので規格より大きいことがあり、アーティファクトカラーの濃さの調整に使う。",
  "signal.vertical_sync.jitter": "同期に対する映像のフィールドごとの上下の揺れ (rms)。1 ラインは表示画像の 2 行分。",
  "signal.vertical_sync.attenuation_pct": "垂直同期 (幅広パルス) の振幅を下げる。受像機の積分回路がしきい値に届かなくなると垂直発振器が自走して画面が流れる。",
  "signal.vertical_sync.noise_ire": "垂直同期 (幅広パルス) に乗る雑音。積分回路が取り損ねる・早くトリガすると画面が跳ねたり流れたりする。",
  "vbi.enabled": "垂直帰線区間に字幕・試験信号などのデータを載せる。普段は画面外だが、画面が流れる・上下位置をずらすと見える。",
  "vbi.closed_caption": "EIA-608 のクローズドキャプション。ライン 21 に 503 kHz のランインと 2 バイトのデータが載る (画面上端に白い点線として見える)。",
  "vbi.caption_text": "字幕として送る文。行ごとに 1 つの字幕になる。*斜体* _下線_ {red} {yellow} などで属性を変えられる (EIA-608 の行中コード、1 桁の空白になる)。á é ñ ç ♪ ¿ ® なども送れる。",
  "vbi.caption_mode": "ポップオンは画面外のメモリで組み立ててから一度に出す (映画)。ロールアップは下から 1 行ずつ押し上げる (生放送)。ペイントオンは届いた文字から順に描く。",
  "vbi.caption_channel": "CC1/CC2 はライン 21 (第 1 フィールド)、CC3/CC4 はライン 284 (第 2 フィールド) で送る。デコーダのチャンネルと合わないと何も出ない。",
  "vbi.vits": "白バー・2T パルス・変調パルス・変調階段波とマルチバースト (NTSC ライン 17/18、PAL 17/18)。",
  "vbi.vitc": "SMPTE 12M の垂直間隔タイムコード (NTSC ライン 14/16、PAL 19/21)。90 ビットの白黒の縞。",
  "vbi.teletext": "PAL は WST テレテキスト (6.9 Mbit/s)、NTSC は NABTS。VHS の輝度帯域では潰れて灰色の帯になる。",
  "vbi.teletext_system": "NTSC の文字多重の方式。JTES は日本の文字放送 (ITU-R System D) で、14〜16・21 H / 277〜279・284 H のうち字幕・VITC が使っていないラインに、(272,190) 符号付きの 296 ビットのデータラインを送る。PAL は常に WST。",
  "vbi.teletext_lines": "文字多重に使うライン数 (フィールドあたり)。",
  "vbi.jtes_program": "JTES で送る番組の番号 (マガジン 1)。受像機の文字放送受信機で同じ番号を選ぶと見える。番組は最初のライン対 (例: 14 H / 277 H) で 1 フィールドに 1 パケットずつ送る。",
  "vbi.jtes_header": "各ページの上端 (ヘッダ文表示領域、小形文字) に出す文。後ろに番組・ページ番号が付く。漢字は小形にないので空白になる。{red} などの色指定が使える。",
  "vbi.jtes_pages": "ページの本文。--- だけの行でページを分け、上から 1, 2, 3… ページになる。標準の文字で 1 行 15 字 × 8 行。\n{red} {green} {yellow} {blue} {magenta} {cyan} {white} {black} で文字色、{dim-red} などで半輝度、{bg:blue} で背景色 ({bg:none} で透明)、{small} {medium} {normal} {wide} {tall} {double} で大きさ、{flash}…{/flash} でフラッシング、{reverse}…{/reverse} で反転、{conceal}…{/conceal} で受信側が解除するまで隠す。漢字は JIS 第 1・第 2 水準 (1983 年版) の字だけ送れる (ない字は〓)。",
  "vbi.jtes_superimpose": "ページデータヘッダのスーパーを立てる。受信機はラスタ (青い背景) を塗らず、テレビ映像に文字を重ねる。",
  "vbi.wss": "PAL はライン 23 前半の WSS、NTSC はライン 20 の CGMS-A (IEC 61880)。",
  "decoder.v_hold_pct": "垂直発振器の自走周波数のずれ。少し負 (自走が遅い) なら垂直同期で引き込まれる。正や大きく負にすると同期が取れず、画面が上下に流れて帰線区間の黒帯が見える。",
  "decoder.v_sync_window": "自走周期の終わりから、垂直同期を受け付ける範囲の割合。広いと引き込みやすいが、雑音で早めにトリガして画面が跳ねやすい。",
  "decoder.v_integrator_us": "垂直同期分離の RC 積分の時定数。短いと水平同期・雑音でも誤トリガし、長いと弱い同期を取り損ねる。",
  "decoder.vertical_position": "画面の上下位置。負にすると画面が下がり、上に帰線区間 (VITS・字幕のデータ) が見えてくる。",
  "decoder.caption_display": "受像機の字幕デコーダ (EIA-608)。垂直同期から数えたライン 21 / 284 を読み、32 桁 × 15 行の字幕を画面に出す。パリティ誤りの文字は■、取れなかったバイトは抜ける。",
  "decoder.teletext_display": "受像機の文字放送受信機 (JTES)。14〜16・21 H / 277〜279・284 H のデータラインをスライスし、(272,190) 符号で誤り訂正、CRC で検査したデータグループからページを蓄えて、選んだページを画面に出す。ページが届くまでは「さがしています」と出る。VHS の輝度帯域ではデータが潰れるので、テープを通すと受からない。",
  "decoder.teletext_program": "受信する番組番号。送出側の番組番号と合わないと何も受からない。",
  "decoder.teletext_page": "表示するページ。ページは数秒ごとに巡回して送られるので、切り替えてから表示まで少し待つ。",
  "decoder.teletext_reveal": "クイズの答えなど、送出側がコンシールで隠した部分を表示する。番組かページを変えると、隠した状態に戻る。",
  "decoder.teletext_font":
    "文字放送の文字を描くフォント。jiskan16 が受信機の漢字 ROM の字形。文字は、表示区画の大きさに合わせて描く。\n" +
    "罫線、モザイク、外字、字幕用の記号は変わらない。フォントにない文字は jiskan16 で描く。",
  "decoder.caption_font":
    "字幕の文字を描くフォント。5×7 ドットが、受像機の文字発生器の字形。文字は、32 桁 × 15 行の升に合わせて描く。\n" +
    "フォントにない文字は 5×7 ドットで描く。",
  "decoder.caption_channel": "表示する字幕のチャンネル。CC1 が普通の字幕、CC3 は第 2 フィールドの字幕 (第 2 言語など)。",
  "signal.horizontal_sync.jitter": "ラインごとの水平同期後縁の揺れ (rms)。水平 AFC が追従しきれないと画像が左右に揺れる。",
  "signal.horizontal_sync.attenuation_pct": "水平同期パルスの振幅を下げる。弱すぎると水平 AFC が同期を見失う。",
  "signal.horizontal_sync.noise_ire": "水平同期パルスに加える雑音 (rms)。同期検出が不安定になり、水平位置が揺れる。",
  "signal.color_burst.jitter": "ラインごとのバースト位相の揺れ (rms)。受像機の色副搬送波 PLL が追従し、色相の揺れになる。",
  "signal.color_burst.attenuation_pct": "受像機が色副搬送波の位相・振幅基準に使うカラーバーストの振幅を下げる。ACC やカラーキラーの動作に影響する。",
  "signal.color_burst.noise_ire": "カラーバースト区間に加える雑音 (rms)。PLL の位相推定が不安定になる。",
  "signal.chroma_subcarrier.jitter": "映像中の色副搬送波のラインごとの位相揺れ (rms)。バーストは変えず、色相や彩度に揺れが出る。",
  "signal.chroma_subcarrier.attenuation_pct": "映像中の色副搬送波の振幅を下げる。色が薄くなる。",
  "signal.chroma_subcarrier.noise_ire": "映像中の色副搬送波に加える雑音 (rms)。色の粒状ノイズになる。",

  // デコーダ
  "decoder.yc_separation":
    "輝度と色の分離方式。ノッチは安価な方式でドットクロールや虹色のクロスカラーが出る。" +
    "くし形はそれらを抑えるが、縦方向の色の境目がにじみ、色の境目に沿ってドットが残る (PAL は 2 ライン離れたラインと比べるので、にじみが大きい)。" +
    "適応くし形は横の相関を画素ごとに調べ、縦縞の境目ではくし形だけで分離するのでそこのドットは消えるが、" +
    "横縞 (縦に色が変わる) の境目のドットは残る。" +
    "2 次元適応は縦の相関も調べ、水平・垂直・水平×垂直のバンドパスを切り替えるので、" +
    "縦横どちらの色の境目でもドットがほとんど出ない。" +
    "3 次元は画面バッファ (フレームメモリ) に持った前のフレーム (NTSC 1 フレーム / PAL 2 フレーム前) と比べるので、" +
    "静止部分ではクロスカラーもにじみもほぼ出ない。テープ再生のように時間軸や色の位相がフレームごとに揺れると効きが落ちる。",
  "decoder.motion_adaptive":
    "3 次元 Y/C 分離の動き適応。動きを検出した部分だけ 2 次元の分離 (「3D: 動き部分の分離」で選ぶ) に切り替える。" +
    "切ると常にフレームくし形になり、動く部分に前のフレームの絵が色の縞・二重像として残る。",
  "decoder.motion_fallback":
    "3 次元 Y/C 分離で動きを検出した部分 (と、画面バッファがたまる前) に使う 2 次元の分離方式。" +
    "くし形は縦縞・横縞どちらの色の境目にもドットが出る。適応くし形は縦縞の境目のドットが消え、横縞の境目のドットは残る。" +
    "2 次元適応は水平・垂直・水平×垂直のバンドパスを切り替え、どちらの境目のドットも抑える。",
  "decoder.motion_threshold_ire":
    "3 次元 Y/C 分離で動きとみなすフレーム間差。小さいと雑音でもラインくし形に逃げ、大きいと動く部分にクロスカラーの残像が出る。",
  "decoder.frame_buffer_bits":
    "3 次元 Y/C 分離の画面バッファのビット数 (同期先端〜ピークを量子化)。少ないと静止部分にも量子化雑音や色の等高線が乗る。0 で量子化しない。",
  "decoder.ynr_strength":
    "再生輝度のノイズ低減。1H 遅延線の巡回ローパスで上下のラインと揃わない成分を取り出し、小さい分だけを引く。上下のラインが大きく違う所では働かない。3 倍モードの実機は 0.55 前後から、標準モードは 0.35 前後から。強いほど縦方向の細かい模様が甘くなる。",
  "decoder.dnr_strength":
    "デッキ側のデジタル 3D-DNR。1 フレーム前の NR 後の画と輝度・色差を別々に比べ、小さい差だけをノイズとして引く。1 で巡回係数 7/8。強いほど静止部分のノイズは減るが、淡い動きに残像が出る。",
  "decoder.dnr_motion_threshold_ire":
    "フレーム間の差がこれ以上なら動きとみなして補正をやめる。補正量の上限もこの 3/8 になる。実機の LSI は約 4〜5.5 IRE。大きくするとノイズは減るが残像が増える。",
  "decoder.nr_bits":
    "3D-DNR の前後の ADC・DAC のビット数。実機は 8〜10 bit。少ないほど量子化段差が見え、0 は量子化なし。3D-DNR が 0 なら量子化も通らない。",
  "decoder.chroma_bw_mhz": "受像機で復調した後の色差の帯域。小さいほど色がにじむ。I/Q (I 広帯域) 方式では I の帯域。",
  "encoder.setup":
    "送り側の黒レベル。北米の NTSC (RS-170A / SMPTE 170M) は 7.5 IRE、法令改正前の日本の NTSC-J は 0 IRE (セットアップなし)。" +
    "白は 100 IRE のままなので、黒〜白の振幅と色信号の振幅も変わる。",
  "encoder.white_point":
    "番組を作ったモニタの基準白 (視聴者が順応している白)。北米は D65、日本は 9300 K + 27 MPCD。受像機の色温度と同じなら色かぶりは出ない。",
  "encoder.gamma":
    "送り側のガンマ補正 (逆特性) が想定する受像機のガンマ。RGB を 1/γ 乗して送る。NTSC は 2.2 (SMPTE 170M の OETF は約 1/0.45)。" +
    "入力画像は sRGB (≒ 2.2 乗) とみなすので 2.2 で素通し。撮像管カメラ経由ではカメラ側のガンマを使う。",
  "decoder.luma_shelf_db":
    "受像機の輝度経路のハイシェルフ (画質調整の輪郭補正)。Y/C 分離のあとに掛ける。正で輪郭が立ちリンギングが出て、負で甘くなる。0 で素通し。",
  "decoder.luma_shelf_mhz": "輝度ハイシェルフのコーナー周波数。これより上の帯域が持ち上がる (下がる)。",
  "decoder.chroma_shelf_db":
    "復調後の色差のハイシェルフ。正で色の輪郭が立ち (にじみが減るように見える)、負でさらににじむ。0 で素通し。",
  "decoder.chroma_shelf_mhz": "色差ハイシェルフのコーナー周波数。色差帯域より低めに置くと効きが分かりやすい。",
  "decoder.gamma":
    "受像機 (ブラウン管) のガンマ。実際の管は 2.2〜2.8 程度。送り側の想定より大きいと暗部が沈んで硬い絵に、小さいと白っぽく眠い絵になる。",
  "decoder.setup":
    "受像機が黒とみなすレベル。送り側と食い違うと、7.5 IRE の信号を 0 IRE の受像機で見れば黒が浮いて全体が白っぽく、" +
    "0 IRE の信号を 7.5 IRE の受像機で見れば暗部がつぶれて黒に沈む。",
  "decoder.white_point":
    "受像機 (ブラウン管) の色温度。D65 の番組を D93 の受像機で見ると青白く、D93 の番組を D65 の受像機で見ると黄ばんで見える。",
  "decoder.chroma_demod":
    "NTSC 受像機の色復調方式。I/Q (I 広帯域) は I を約 1.3 MHz、Q を約 0.5 MHz で通し、I を遅延線で Q に揃える本来の方式。" +
    "R-Y・B-Y 2 軸は ±0.5 MHz で色差 2 つを検波し、G-Y = −0.51(R-Y) − 0.19(B-Y) のマトリクスで作る、市販機の大半の方式。" +
    "X・Z 2 軸は真空管時代の方式で、X・Z 復調出力を R-Y・B-Y 増幅管に入れ、3 本の色差増幅管の共通カソード電圧だけで G-Y 管を動かす。" +
    "増幅率がそろった 3 管ではどこかに誤差が残り、初期値では G-Y が約 −23° ずれる (緑〜マゼンタの色相・濃さが変わる)。",
  "decoder.narrow_bw_mhz": "Q・R-Y/B-Y・X/Z を通す狭帯域側の色差帯域。実機は約 0.5 MHz。",
  "decoder.xz_x_axis_deg": "X 復調軸の位相。B-Y 軸を 0°、R-Y 軸を 90°、I 軸を 123° として、色差増幅管で反転した後の向きで表す。",
  "decoder.xz_x_gain": "X 復調出力の利得。I/Q を検波した出力に対する倍率。",
  "decoder.xz_z_axis_deg": "Z 復調軸の位相 (Q 軸が 33°)。",
  "decoder.xz_z_gain": "Z 復調出力の利得。",
  "decoder.xz_cathode_k":
    "3 本の色差増幅管の共通カソード抵抗による結合。E_K = k(E_X + E_Z) で、k = gm·Rk / (1 + 3·gm·Rk)。" +
    "1/3 に近づく (Rk が大きい) ほど G-Y 管の出力は大きくなり、R-Y・B-Y から引かれる分も増える。",
  "decoder.burst_pll":
    "色副搬送波の PLL がバーストに追従する速さ (ライン単位)。1 = ラインごとに即時同期。" +
    "小さくするとテープのライン単位の位相ゆらぎを取り切れず、NTSC では色相の横縞、PAL では彩度のむらになる。" +
    "実機の APC は 0.1〜0.3 程度で、発振器の周波数ずれが定常的な色相ずれとして残る。",
  "decoder.clocks.chroma.offset_ppm":
    "受像機の色副搬送波発振器 (水晶 VCXO) の自走周波数のずれ。PLL の追従が 1 未満だと定常位相誤差が残り、" +
    "NTSC では画面全体の色相ずれ (色合いツマミで直す類のもの)、PAL では彩度低下になる。0 で理想的な発振器。14 ppm ≒ 50 Hz (NTSC)。",
  "decoder.clocks.chroma.drift_ppm": "色副搬送波発振器の温度などによるゆっくりした不規則な周波数変化 (rms)。PLL の追従が有限だと色相がゆっくりさまよう。",
  "decoder.clocks.chroma.wow_ppm": "色副搬送波発振器の遅い周期的な周波数の揺れ。色相がゆっくり行き来する。",
  "decoder.clocks.chroma.wow_hz": "色副搬送波のワウの周期。0.1 Hz なら約 10 秒で色相が一周する。",
  "decoder.clocks.chroma.flutter_hz": "色副搬送波のフラッタの周期。電源リプル (50/60 Hz とその高調波) に近いと横縞の色むらになる。",
  "decoder.clocks.chroma.flutter_ppm": "色副搬送波発振器の速い周期的な周波数の揺れ (電源リプル・振動など)。色相が細かく揺れ、周波数によっては横縞になる。",
  "decoder.clocks.chroma.jitter_ns": "色副搬送波の基準位相のラインごとの揺れ (rms)。1 ns ≒ 1.3° (NTSC)。色相のライン単位のざらつきになる。",
  "decoder.clocks.horizontal.offset_ppm":
    "水平発振器の自走周波数のずれ。水平 AFC の追従が有限だと画面全体が横にずれ (≒ ずれ × 1 ライン × (1 − 追従) / 追従)、" +
    "引き込み範囲を超えると同期が外れて画面が斜めに裂ける。",
  "decoder.clocks.horizontal.drift_ppm": "水平発振器のゆっくりした不規則な周波数変化 (rms)。画面の横位置がゆっくりさまよう。",
  "decoder.clocks.horizontal.wow_ppm": "水平発振器の遅い周期的な周波数の揺れ。画面がゆっくり左右に揺れる。",
  "decoder.clocks.horizontal.wow_hz": "水平発振器のワウの周期。0.1 Hz なら約 10 秒で画面が左右に一往復する。",
  "decoder.clocks.horizontal.flutter_hz": "水平発振器のフラッタの周期。電源リプルに近いと縦の線が細かく波打つ。",
  "decoder.clocks.horizontal.flutter_ppm": "水平発振器の速い周期的な周波数の揺れ (電源リプルなど)。縦の線が波打つ。",
  "decoder.clocks.horizontal.jitter_ns": "水平発振器のラインごとの時間の揺れ (rms)。1 サンプル ≒ 70 ns (NTSC)。縦の輪郭がぎざぎざになる。",
  "decoder.clocks.vertical.offset_ppm":
    "垂直発振器の周波数ずれ (垂直ホールドの自走周期にさらに掛かる)。同期の窓の中なら引き込まれ、外れると画面が上下に流れる。",
  "decoder.clocks.vertical.drift_ppm": "垂直発振器のゆっくりした不規則な周波数変化 (rms)。窓の端にいると、ときどき同期が外れて流れる。",
  "decoder.clocks.vertical.wow_ppm": "垂直発振器の遅い周期的な周波数の揺れ。",
  "decoder.clocks.vertical.wow_hz": "垂直発振器のワウの周期。同期が外れているときの上下の流れの速さを変える。",
  "decoder.clocks.vertical.flutter_hz": "垂直発振器のフラッタの周期。自走中に画面が上下に細かく震える。",
  "decoder.clocks.vertical.flutter_ppm": "垂直発振器の速い周期的な周波数の揺れ。",
  "decoder.clocks.vertical.jitter_ns": "垂直発振器が自走するときのトリガ時刻の揺れ (rms)。1 ライン ≒ 63.6 µs。自走で流れているときに画面が上下に震える。",
  "decoder.clocks.chroma.drift_time_s": "ドリフトの相関時間。これより長い時間をかけて別の周波数へ移っていく。",
  "decoder.clocks.horizontal.drift_time_s": "ドリフトの相関時間。これより長い時間をかけて別の周波数へ移っていく。",
  "decoder.clocks.vertical.drift_time_s": "ドリフトの相関時間。これより長い時間をかけて別の周波数へ移っていく。",
  "decoder.pal_delay_line":
    "PAL の 1H 遅延線 (PAL-D)。切るとシンプル PAL になり、位相の誤差がライン交互の色相ずれ (ハノーバーバー) として見える。",
  "decoder.acc": "カラーバーストの振幅で色の濃さを自動調整する (ACC)。",

  // テープのフォーマット
  "tape.format":
    "テープのフォーマット。VHS / ベータ / Video8 は同じ方式 (FM 輝度 + 低域変換クロマ) で、搬送波周波数と帯域が違う。" +
    "S-VHS / Hi8 は搬送波を上げて輝度帯域を広げた高画質版で、S 映像でつなぐのが普通。" +
    "Hi8 XR は音声の帯域を避けるフィルタを外して細部を 1 割ほど増やしたもの。" +
    "VHS-C / S-VHS-C は小型カセットで、画質は VHS / S-VHS と同じ。小さいドラムの 4 本のヘッドで記録するので、画面の横ずれの癖が 4 フィールドで一巡する。" +
    "DV (MiniDV) / Digital8 はデジタル記録で、アナログのテープ処理の代わりに「DV」の設定で処理する。" +
    "ベータカム (酸化鉄テープ) / ベータカム SP (メタルテープ) は放送用で、輝度と色差を別のトラックに記録する。カセットの形は近いがベータとは互換性がない。" +
    "U マチック (3/4 インチ) は業務用の低域変換方式で、家庭用より書き込み速度が速く雑音が少ない。SP は搬送波を上げた高画質版。" +
    "1 インチ (Type C) は放送局の編集用で、コンポジット信号をそのまま記録する。",
  "tape.luma_model":
    "FM を計算: 輝度で搬送波を周波数変調し、ヘッド・テープの伝送路とノイズを通して、選んだ検波方式で復調する。" +
    "ベアディング・砂嵐・RF レベルの低下が自然に出る (重い)。簡易: 帯域制限と加算ノイズで近似する (軽い)。",
  "tape.fm_sync_mhz": "シンクチップ (同期の先端) を記録する搬送波周波数。VHS 3.4 MHz、Hi8 5.7 MHz など。",
  "tape.fm_white_mhz": "ホワイトピークを記録する搬送波周波数。シンクチップとの差が周波数偏移。",
  "tape.fm_channel_mhz":
    "再生伝送路 (ヘッド・テープ・再生アンプ) の帯域。狭いと白のエッジで搬送波が弱まり、" +
    "ゼロ交差を見落として白の右に黒い筋 (ベアディング) が出る。ヘッドの摩耗の目安。",
  "tape.fm_demod":
    "再生した FM を輝度に戻す回路の方式。普通の画では差は小さく、RF が弱いときに違いが出る。" +
    "ゼロ交差: 交差の間隔から周期を測る。細部が少し甘く、雑音は少ないが、RF が弱いと振り切れた鋭い点が出る。" +
    "遅延線: 振幅を揃えた信号と遅らせた信号を掛ける。ヒルベルト変換: 位相の進みを直接求める。この 2 つの画はほぼ同じ。" +
    "PLL: 発振器を搬送波に追従させる。細部は最も出るが、雑音も多い。",
  "tape.writing_speed_mps":
    "ビデオヘッドとテープの相対速度。フォーマットとテレビ方式で決まる (VHS NTSC ≒ 5.8 m/s、PAL ≒ 4.85、ベータとベータカム ≒ 6.9 / 5.8、8mm ≒ 3.75 / 3.1)。" +
    "記録波長は 速度 / 周波数 なので、遅いほど同じ汚れでも損失が大きい。",
  "tape.head_loss_um": "ヘッドとテープの損失のうち、デッキの再生 EQ が補っている分。信号は平らに戻るが、雑音は補うぶん持ち上がり、明るいところほどノイズが増える。0.27 は市販の VHS 2 本の実測の平均。",
  "tape.head_spacing_um":
    "再生 EQ が想定していない余分なヘッド・テープ間隔 (ヘッドの汚れ、テープの浮き・摩耗)。損失は 54.6 × 間隔 / 波長 [dB] で、" +
    "搬送波の高い白ほど大きく落ちる (VHS で 0.5 µm だとホワイトで約 21 dB)。ノイズは減らないので S/N が下がり、" +
    "白い部分から先にノイズや砂嵐が出る。色 (低域変換) のノイズも少し増える。",
  "tape.fm_noise": "再生 RF のノイズ (搬送波に対する比)。大きいと白黒の粒状ノイズが増え、トラッキングずれで一気に悪化する。VHS では 0.022 で市販の SP テープ 1 本の実測と同じになる。",
  "tape.color_under_khz": "低域変換クロマの周波数。VHS 629 kHz、ベータ 688 kHz、8mm 743 kHz (NTSC)。",
  "tape.color_under_level": "低域変換クロマの記録レベル (FM 搬送波に対する比)。大きいと鮮やかな色の部分の輝度にモアレが乗る。",
  "output.connection":
    "再生機と受像機の接続。テープを通さないときは、映像を出す機器を受像機へ直接つなぐ。S 映像は Y と C を分けたまま送るので、受像機の Y/C 分離によるドットクロール・クロスカラーが出ない。" +
    "コンポーネントはデッキの中で色を復調し、Y と色差 (Pb = B-Y, Pr = R-Y) で送る。受像機の色副搬送波の同期を通らないので、" +
    "色相の揺れ・ACC・カラーキラー・色相調整は効かない。" +
    "ダイレクト (デジタル / HDMI) はデッキの中で標本化してデジタルのまま送り、受像機の輪郭補正・ガンマ・発振器の揺れも通らない " +
    "(字幕・文字放送は運ばない)。DV とベータカム、テープを通さないときは、映像をデジタルのまま出す。" +
    "RF で受像機につなぐとき (テープを通さずに RF を使うときを含む) と 1 インチ (Type C) はコンポジットになる。",
  "output.direct_sampling":
    "ダイレクト接続の色差の標本化。4:2:2 は色差を水平に 2 画素で 1 つに間引くので、色の細かい縦縞がにじむ。",
  "output.screen_aspect":
    "最終的な表示の縦横比。経路のままでは VHS / NTSC・VCD・LD は 4:3、MUSE / W-VHS は 16:9、" +
    "DVD-Video は「ディスクの画面比」の 4:3 / 16:9 になる。4:3 / 16:9 を選ぶと、その縦横比の正方画素へ変換する。" +
    "16:9 を選ぶと 4:3 の画面を横に引き伸ばした状態 (アナモルフィック) になり、4:3 を選ぶと 16:9 の画面を 4:3 に戻せる。",
  "output.aspect_mode":
    "引き伸ばす: 画面いっぱいに横 (または縦) へ引き伸ばす。アナモルフィック記録を 16:9 テレビで見たときと同じ。" +
    "縦横比を保つ: 元の縦横比を保って収め、余った部分を帯にする。16:9 素材を 4:3 で見ると上下 (レターボックス)、" +
    "4:3 素材を 16:9 で見ると左右 (ピラーボックス) に帯が入る。" +
    "切り落とす: 元の縦横比を保って画面いっぱいにし、はみ出す部分を捨てる。16:9 → 4:3 は左右、4:3 → 16:9 は上下が切れる。",
  "output.bars.fill": "最終画面への変換で出る帯の塗り方。単色か、同じ映像を画面いっぱいに広げてぼかしたもの。帯はテープや受像機を通らず、きれいなまま付く。",
  "output.bars.color": "単色の帯の色。",
  "output.bars.blur_pct": "ぼかしの広がり (標準偏差)。画面の高さに対する割合。",
  "output.bars.brightness": "ぼかした帯の明るさ。1 で元の映像と同じ、小さいほど暗くなり、中央の映像が目立つ。",
  "output.bars.saturation": "ぼかした帯の彩度。0 で白黒、1 で元の映像と同じ。",
  "output.bars.hue_deg": "ぼかした帯の色相の回転。",
  "output.bars.color_temp": "ぼかした帯の色温度。負で青く、正で赤くなる。",
  "source.bars.fill": "カメラ・動画・静止画を画面に合わせたときに出る帯の塗り方。単色か、同じ映像を画面いっぱいに広げてぼかしたもの。帯も映像の一部としてテープや受像機を通る。",
  "source.bars.color": "単色の帯の色。",
  "source.bars.blur_pct": "ぼかしの広がり (標準偏差)。画面の高さに対する割合。",
  "source.bars.brightness": "ぼかした帯の明るさ。1 で元の映像と同じ、小さいほど暗くなり、中央の映像が目立つ。",
  "source.bars.saturation": "ぼかした帯の彩度。0 で白黒、1 で元の映像と同じ。",
  "source.bars.hue_deg": "ぼかした帯の色相の回転。",
  "source.bars.color_temp": "ぼかした帯の色温度。負で青く、正で赤くなる。",
  "decoder.color_killer": "カラーバーストが弱いとき色を消して白黒表示にする。",
  "decoder.color_killer_mode":
    "カラーバーストの有無の見分け方。位相は、バーストの位相が多くのラインでそろっているかで画面全体の色を切り替え、雑音だけでは色が出ない。" +
    "振幅は、ラインごとにバーストの大きさを検出閾値と比べる。雑音が多いとバーストがなくても色が出る。",
  "decoder.color_killer_threshold_ire":
    "カラーバーストの振幅がこの値より小さいラインの色を消す (規格の振幅は NTSC で 20 IRE、PAL で約 21 IRE)。" +
    "大きくすると少し弱いバーストでも白黒になり、小さくすると弱い信号でも色が残るが色ノイズが出やすい。",
  "decoder.h_pll": "水平同期 (AFC) の追従の速さ。0 = 追従しない、1 = 即時追従。小さいと時間軸の揺れがそのまま見える。",
  "decoder.contrast": "受像機のコントラスト (映像の振幅倍率)。",
  "decoder.brightness": "受像機の明るさ (黒レベルのオフセット)。",
  "decoder.saturation": "受像機の色の濃さ。",
  "decoder.hue_deg": "受像機の色相 (ティント)。NTSC 特有の色ずれを再現・補正できる。",
  "output.deinterlace":
    "Weave は前フィールドと交互に織り込む。Bob は現フィールドのラインを複製。片フィールドは一方のフィールドだけを 2 倍に引き伸ばす (縦解像度半分・約30fps、画面は上下に揺れない)。Blending は隣接ラインの平均。Motion-adaptive Blending は静止部を織り込み、動き部を平均する。Yadif (Yadifmod2) はフィールド単位の静止判定とエッジ方向補間を使うネイティブ実装。QTGMC は未完成の軽量な試作実装。ブロック動き補償とエッジ方向補間のみで、標準QTGMCの全工程、高精度の多段動き推定、時間ノイズ除去、ソースマッチングは未実装。",
  "output.deinterlace_params.weave_temporal_weight_pct":
    "前フィールドを保持する割合。100% で通常の Weave。下げると前フィールドと現フィールド由来の空間補間を混ぜ、櫛状ノイズを弱めます。",
  "output.deinterlace_params.bob_blend_pct":
    "Bob の欠落ラインを、現フィールドの最近傍ラインから上下ラインの平均へ近づける量。0% はライン複製、100% は線形補間です。",
  "output.deinterlace_params.single_field_parity":
    "片フィールド表示で使うフィールド。Even は偶数ライン (0 始まり)、Odd は奇数ラインのフィールドです。",
  "output.deinterlace_params.blend_strength_pct":
    "Blending の補間量。0% は Bob と同じ最近傍ライン、100% は隣接する現フィールドラインの平均です。",
  "output.deinterlace_params.motion_adaptive_threshold":
    "同じ位置の2フィールド前との差がこの値を超えると動きと判定します。小さいほど動き判定が増え、残像は減りますが空間補間が増えます。",
  "output.deinterlace_params.motion_adaptive_blend_pct":
    "動きと判定した部分の空間補間量。0% は最近傍ライン、100% は上下ラインの平均です。静止部では前フィールドを使います。",
  "output.deinterlace_params.yadif_motion_threshold":
    "同じ位置の2フィールド前との差がこの値以下なら静止とみなします。小さくすると時間残像を抑え、大きくすると前フィールドを使う領域が増えます。",
  "output.deinterlace_params.yadif_search_radius":
    "欠落ラインを補うとき、上下ラインの対応を探す水平方向の範囲。大きくすると斜めの輪郭に合わせやすくなります。",
  "output.deinterlace_params.yadif_temporal_weight_pct":
    "静止と判定した部分における前フィールドの混合量。0% は空間補間のみ、100% は前フィールドをそのまま使います。",
  "output.deinterlace_params.qtgmc_block_size":
    "QTGMC風の動き推定に使うブロック幅。高さは幅の半分です。大きいと滑らかな領域に強く、小さいと局所的な動きに追従しやすくなります。",
  "output.deinterlace_params.qtgmc_search_radius":
    "ブロック動き推定の探索範囲。水平方向は画素、垂直方向はフィールドライン単位です。大きいほど大きな移動を追えますが処理が重くなります。",
  "output.deinterlace_params.qtgmc_temporal_weight_pct":
    "動き補償した前フィールドの混合量。下げると時間残像を抑え、上げると静止部のちらつきやノイズを減らしやすくなります。",
  "output.deinterlace_params.qtgmc_sharpness_pct":
    "エッジ方向補間の後に加える輪郭強調。大きくすると細部が立ちますが、リンギングやノイズも目立ちます。",

  // コンポジットの有無
  "encoder.enabled":
    "オフにすると NTSC / PAL の信号を作らず、映像をデジタルのまま流す。撮像管カメラや OSD、DV、キャプチャだけを試すとき用。" +
    "DV と組み合わせると FireWire (i.LINK) 取り込みと同じ経路になる。",

  // DV
  // ベータカム
  "betacam.c_fm_low_mhz": "色差トラックの搬送波の下端 (色差が負のピーク)。ベータカム 4.0 MHz、SP 5.6 MHz。",
  "betacam.c_fm_high_mhz": "色差トラックの搬送波の上端 (色差が正のピーク)。ベータカム 5.7 MHz、SP 7.3 MHz。輝度トラックより低い。",
  "betacam.tbc":
    "2 本のトラックの同期を測って時間軸を直す。切ると、1/2 に圧縮してある色は伸張で輝度の 2 倍揺れ、輪郭から色がはみ出す。" +
    "「TBC」のグループ (外付けの TBC) は使わない。",
  "betacam.tbc_range_us": "内蔵 TBC が直せるずれの大きさ。走行系の揺れやサーチのスキューがこれを超えると、超えたぶんが残る。",
  "betacam.head_jitter_ns": "輝度と色差のヘッドが別々に揺れる量 (rms)。TBC を切ると、輝度と色の位置がラインごとにばらつく。",
  "betacam.track_skew_ns": "2 本のトラックの読み出しの時間差。TBC を切ると、色が輝度に対してこの 2 倍ずれる。",
  "betacam.gain_mismatch_pct": "記録側で B-Y のレベルが R-Y に対して狂う量。0 以外では色相と彩度が変わる。",
  "betacam.show_ctdm": "伸張する前の色差トラックの信号を白黒で出す。左から同期、R-Y (前半)、B-Y (後半) の順に、横に半分に縮んだ画が並ぶ。",
  "type_c.tbc": "再生機の TBC。水平同期とカラーバーストで時間軸を直す。切ると画が横に揺れ、色相もラインごとに乱れる。",
  "type_c.tbc_range_us": "TBC が直せるずれの大きさ。走行系の揺れやサーチのスキューがこれを超えると、超えたぶんが残る。",
  "type_c.velocity_comp":
    "ラインの途中で変わる時間軸のずれも直す。切ると TBC はラインの頭しか合わせないので、画面の右へ行くほど色相がラインごとにばらつき、横縞の色むらになる。" +
    "ずれの大きさは走行系のジッタで決まる。",
  "type_c.residual_ns": "TBC で直しきれずに残る揺れ (rms)。1 ns で色相が約 1.3° (PAL は 1.6°) ずれる。",
  "type_c.sync_head":
    "テープはドラムに 346° しか巻かれず、映像ヘッドは垂直帰線区間の約 10 ラインを記録できない。オンならその区間を別のヘッドで記録する。" +
    "オフでは同期だけを作り直し、そこにある VBI のデータは消える。",

  "dv.bitrate_scale":
    "1 セグメント (5 マクロブロック) に割り当てる符号量の倍率。1 が規格どおり (25 Mbps)。" +
    "下げると、細かい絵柄やノイズの多い所のブロックノイズ・モスキートノイズが目立つ。",
  "dv.dct_248":
    "上下のライン (別フィールド) の食い違いが大きいブロックを、2 フィールドの和と差に分けて変換する。" +
    "切ると動きのある所の横縞 (コーミング) を 8×8 のまま符号化して粗くなる。",
  "dv.noise_rate":
    "テープのデータが化けるバーストノイズの頻度。読み取り順に連続したマクロブロックにバイト誤りが乗る。" +
    "誤り訂正で直せない分は修整されるか、見逃されて化けたまま (縞・格子・色のずれたブロック) 復号される。",
  "dv.noise_length": "バーストノイズ 1 回の平均の長さ (マクロブロック数)。画面の 48 ラインの帯に沿って左から右へ続き、長いと下の段へ移る。",
  "dv.noise_density":
    "バーストノイズの区間で 1 バイトが化ける確率。マクロブロック (77 バイト) あたり 4 バイトまでは誤り訂正で直る。",
  "dv.ecc": "誤り訂正 (内符号のリード・ソロモン)。オフにすると誤りはすべて化けたまま復号される (壊れたファイルの再生に近い)。",
  "dv.ecc_miss": "訂正しきれない誤りを検出し損ねる確率。見逃すと明るさや色の飛んだブロックになる。検出できた誤りは前のフレームで埋められるが、そこに符号の続きを置いていた細かい絵柄のブロックには縞や市松が乗る。",
  "dv.concealment":
    "読めないブロックを前のフレームの同じ位置で埋める。動く映像ではモザイク状の残像になる。" +
    "切ると壊れたブロックがでたらめな色のまま出る。",
  "dv.error_rate": "マクロブロックごとの読み取りエラー (検出されて修整される) の確率 [1/フレーム]。",
  "dv.burst_rate": "テープの傷などで読めない区間 (ドロップアウト) の頻度。",
  "dv.burst_length": "ドロップアウト 1 回の平均の長さ [5 マクロブロック]。27 で 1 トラック (画面の 48 ラインの帯 1 段)。",
  "dv.head_clog_rate":
    "ヘッドの目詰まり。片方のヘッドなら 1 本おきのトラック (画面に散らばったブロック) が、両方なら画面全体が前のフレームで止まる。",
  "dv.head_clog_frames": "目詰まり 1 回の平均の長さ [フレーム]。長いほど修整の残像が長く続く。",
  "dv.edge_loss":
    "ヘッドの汚れや当たりのずれで、トラックの端が読めない割合 (平均)。画面の左端が広く、右端が狭く、段ごとに違う幅で前のフレームのまま残る。カメラをパンすると目立つ。",

  // キャプチャ
  "capture.enabled": "受像した映像をキャプチャ機器でデジタル化・圧縮した状態にする。",
  "capture.levels":
    "ビデオレンジ (16-235) とフルレンジの扱い。誤ると黒が浮いてくすむ (黒浮き) か、" +
    "黒つぶれ・白飛びが起きる。",
  "capture.chroma_subsampling": "色差の間引き方。4:2:0 は縦横、4:1:1 は横方向に強く色解像度が落ちる。",
  "capture.adc_bits": "ADC の量子化ビット数。少ないほどグラデーションに段 (バンディング) が出る。",
  "capture.codec": "取り込んだ映像を圧縮する。ビットレートが足りないと、圧縮方式ごとに違う崩れ方をする。",
  "capture.codec_type":
    "圧縮方式。MPEG-2 は 8×8 のブロックノイズとモスキートノイズが出る。" +
    "Motion JPEG は 1 枚ずつ独立に圧縮するので動きでは崩れないが、同じ画質に数倍のビットレートが要り、足りないと画面全体がタイル状になる (5000 kbps 以上が目安)。" +
    "H.264 / VP9 / AV1 はブロックの境目をならすため、足りないときはノイズや細かい模様が消えて塗りつぶしたようにぼける。" +
    "後のものほど大きいブロックと細かい予測を使う。処理は重く、AV1 が最も重い。",
  "capture.bitrate_kbps": "目標ビットレート (29.97 fps 換算)。低いほどブロックノイズが増える。",
  "capture.gop": "I フレームの間隔。長いと I フレームで画質が周期的に切り替わる (ポンピング)。Motion JPEG では使わない。",
  "capture.motion_search": "動き補償の探索範囲。0 で動き補償なし (動きのある部分が崩れやすい)。Motion JPEG では使わない。",
  "capture.rate_control": "レート制御の追従の速さ。大きいほど場面ごとに画質が「呼吸」するように変わる。",
  "capture.frame_drop_rate": "コマ落ち (前フレームの繰り返し) の確率。",

  // 音声
  "audio.enabled": "動画ファイルの再生と書き出し時に、音声トラックへ劣化を適用する。",
  "audio.mode":
    "リニア: 固定ヘッドのノーマル音声。左右を別トラックとして扱う狭帯域の音で、ヒスやワウフラッタがある。\n" +
    "Hi-Fi: 回転ヘッドの FM 音声。1.3/1.7 MHz (NTSC)・1.4/1.8 MHz (PAL) の搬送波を実際に生成し、テープの RF 雑音とキャリア低下を経て I/Q 検波で復調する。ステレオ・広帯域だがヘッド切替バズが出る。",
  "audio.video_sync":
    "映像と音声は同じテープに記録されているので、テープの欠陥は両方に同じ時刻に出る。オンにすると、映像のトラッキングずれ・しわ・ドロップアウト・ワウ・ヘッド切替を音声にも反映する " +
    "(Hi-Fi はノイズバーが通る瞬間にキャリアが落ちてノイズが増え、リニアはしわやドロップアウトでこもる)。音声だけの「ドロップアウト」は使わなくなる。映像のテープを通さないとき・デジタル音声では無効。",
  "audio.rf_sync":
    "RF (放送受信・RF 接続) を通すとき、映像のスノーと同じ受信状態で FM 音声のノイズを足す。スノー量・受信レベル (AGC 有効時はフラッターも) に応じて、サーというヒスが増える。" +
    "電波が弱くて C/N が閾値を割ると、パチパチというクリックが出る (スノーが非常に多いとき)。放送受信はテープに録音され、RF 接続はテレビ側の出口に乗る。",
  "audio.low_cut_hz": "リニアトラックの低域カットオフ。大きいほど低音が痩せる。",
  "audio.high_cut_hz": "リニアトラックの録音・再生アンプの高域カットオフ。テープ速度とヘッドによる損失はこれとは別に掛かる。",
  "audio.tape_speed":
    "リニアトラックのテープ速度 (SP に対する比。標準 1、3倍モード (EP) 0.333、LP 0.5)。SP は NTSC 33.35 mm/s、PAL 23.39 mm/s。" +
    "再生 EQ は SP 用のままなので、遅くすると波長が短くなってスペーシング損失とギャップ損失で高域がこもる。",
  "audio.head_gap_um": "音声ヘッドのギャップ長。波長がギャップと等しくなる周波数 (速度 / ギャップ、3倍モードで 1 µm なら約 11 kHz) で出力が消える。SP 標準の状態では影響しない。",
  "audio.head_spacing_um": "音声ヘッドとテープの余分な間隔 (ヘッドの汚れ、テープの摩耗)。高域ほど指数的に落ちる。",
  "audio.drive_db": "録音レベル。上げるとテープ飽和で歪む。",
  "audio.hiss_db": "リニアトラックのテープヒス (サーッというノイズ) の量。色を変えるとスペクトルが変わる (ピンクは 1/f、ブラウンは 1/f²)。Hi-Fi は「FM RF ノイズ」で調整する。",
  "audio.hiss_color": "ヒスのスペクトルの色。ホワイトは全帯域で平坦 (シャー)、ピンクは 1/f (サー)、ブラウンは 1/f² (ゴー)。"
    + "リニアトラックで使う。Hi-Fi (FM) は復調ノイズが三角雑音 (高域ほど強い) になるため色は選べず、量は FM RF ノイズで調整する。",
  "audio.warmth":
    "テープらしい温かみ。非対称な飽和で偶数・奇数倍音を足し、硬いデジタル的な音を丸める。" +
    "大きいほど低域がふくらみ、高域の刺さりが取れる (ChowTapeModel などの saturation に相当)。",
  "audio.wow_pct": "ゆっくりした速度変動による音程の揺れ。",
  "audio.flutter_pct": "速い速度変動による音のざらつき・震え。",
  "audio.dropout_rate": "音が一瞬こもって痩せるドロップアウトの頻度 (回/秒)。",
  "audio.bias_level":
    "リニアトラックの交流バイアスの磁界 (保磁力 Hc の倍数、磁性体モデルが J-A のとき)。2 前後でほぼ直線に録音できる。" +
    "足りないと小さい音がデッドゾーンで歪み (クロスオーバー歪み)、大きい音も早く潰れる。多すぎると感度が落ちる (録音レベルで補われる)。",
  "audio.hifi_buzz": "Hi-Fi 音声のヘッド切替バズ (ブーンという雑音) の量。トラッキングずれでも増える。",
  "audio.hifi_rf_noise_db": "Hi-Fi FM の搬送波に乗る RF 雑音の量。コンパンダを切ったときの復調後のヒス rms にほぼ一致する。"
    + "小さいほど SN-R が良く、上げるほど FM のしきい値効果でノイズが急増し、やがて復調が破綻する。",
  "audio.hifi_preemphasis_us": "Hi-Fi FM 音声のプリエンファシス時定数。記録時に高域を上げ、再生時に同じ特性で戻す。大きいほど高域の持ち上げが下がる。",
  "audio.hifi_deviation_khz": "Hi-Fi FM 音声の周波数偏移。小さいほど大きな音で早く歪み (偏移限界のクリップ)、大きいほど余裕がある。",
  "audio.hifi_compand": "Hi-Fi FM 音声の 2:1 コンパンダの強さ。記録で圧縮し再生で伸長する。静かな部分のノイズを抑えるが、強いと音の立ち上がりでポンピングする。",
  "audio.hum_db": "電源ハム (グラウンドループによるブーン音) の量。",
  "audio.hum_hz": "電源周波数。東日本 50 Hz、西日本・北米 60 Hz。",
  "audio.agc": "自動録音レベルの強さ。音量のポンピングや無音部のノイズの持ち上がりが起きる。",
  "audio.sample_rate_hz": "ADC のサンプリング周波数。低いほど高音がこもる。デジタル音声でも効く。",
  "audio.bits": "キャプチャ ADC の量子化ビット数。少ないほど量子化ノイズが増える。",
  "audio.mono": "音声をモノラルにまとめる。",
  "audio.digital_adpcm": "IMA ADPCM (1 サンプル 4 bit) で圧縮・復号する。ADC のサンプリング周波数・ビット数の後に掛かり、大きな音ほど荒い量子化ノイズと粒状感が乗る。サンプリング周波数を下げると電話・ゲーム機のような音になる。",
  "audio.digital_adpcm_bits": "IMA ADPCM の 1 サンプルあたりのビット数。4 bit が標準、3 bit は更に粗く、ざらついた音になる。",
  "audio.digital_error_rate":
    "デジタル音声で誤り訂正しきれない誤りが起きる頻度 (回/秒)。デジタルは少しずつ劣化せず、誤りがなければ完全にきれいで、起きたところだけ突然壊れる。",
  "audio.digital_burst_ms": "1 回の誤りが続く時間の平均。音声フレーム単位で始まり、終わる。",
  "audio.digital_frame_ms": "誤りが始まる・終わる単位の音声フレームの長さ。DVD の AC-3 は 32 ms、DV はおよそ 33 ms。",
  "audio.digital_mute": "誤りが「無音」になる起きやすさ。フレームを捨てて音が飛び、前後でブツッとクリックが出る。",
  "audio.digital_repeat": "誤りが「繰り返し」になる起きやすさ。直前のフレームや短い断片を回し続けて「ダダダダ」となる。",
  "audio.digital_noise": "誤りが「復号ノイズ」になる起きやすさ。復号に失敗した符号語がバリバリ・ザーという音になる。",
  "audio.codec_kbps": "書き出し時の AAC ビットレート。低いほど圧縮ノイズが増える。",
};

// ---- 今の設定で効かないコントロールの判定 ----
// パイプライン (crates/rarvs-ntsc/src/pipeline.rs ほか) の分岐に合わせる。向こうを変えたらここも直す。

/** コンポジット信号 (エンコーダ → 受像機) を通すか */
const composite = (p: Params) => p.encoder.enabled;
/** ベータカムの記録・再生を通すか (コンポジットを通さなくても効く) */
const betacamTape = (p: Params) => p.tape.enabled && isBetacamFormat(p.tape.format);
/** 1 インチ Type C の記録・再生を通すか (コンポジット信号を通すときだけ) */
const typeC = (p: Params) => composite(p) && p.tape.enabled && isDirectCompositeFormat(p.tape.format);
/** アナログのテープ処理 (FM 記録・走行系) を通すか */
const analogTape = (p: Params) => (composite(p) || betacamTape(p)) && p.tape.enabled && !isDigitalFormat(p.tape.format);
/** 低域変換クロマのテープ処理 (外付けの TBC を含む) を通すか */
const colorUnder = (p: Params) => analogTape(p) && !betacamTape(p) && !typeC(p);
/** 長い欠落の扱い。ベータカムと Type C ではノイズバーだけに効く */
const docLong = (p: Params) => analogTape(p) && p.tape.dropout_compensation && (colorUnder(p) || p.tape.doc_noise_bars);
/** DV の記録・再生を通すか (コンポジットを通さなくても FireWire 取り込みとして効く) */
const dvTape = (p: Params) => p.tape.enabled && isDigitalFormat(p.tape.format);
const fmModel = (p: Params) => p.tape.luma_model === "fm" || betacamTape(p) || typeC(p);
const nonlinearMag = (p: Params) => p.tape.magnetic_model !== "linear";
/** 受像機のチューナで受けるか (テープを通さないなら、RF の位置によらない) */
export const tunerIn = (p: Params) => p.rf.enabled && (!p.tape.enabled || p.rf.placement !== "before_tape");
/** 受像機への接続を選べるか (rarvs-ntsc の Params::connection と同じ条件) */
const connectionFree = (p: Params) => !tunerIn(p) && !(p.tape.enabled && isDirectCompositeFormat(p.tape.format));
/** 実際に使われる接続 */
export const connection = (p: Params): Connection => (connectionFree(p) ? p.output.connection : "composite");
/** AV ケーブルのノイズが乗るか。ディスクのプレイヤーは自分の出力端子から直接つなぐ */
const avCable = (p: Params) => {
  if (p.muse.enabled || p.wvhs.enabled || p.vcd.enabled) return false;
  if (p.dvd.enabled) return p.dvd.output !== "direct";
  if (p.ld.enabled || p.ced.enabled) return true;
  return composite(p) && !tunerIn(p) && connection(p) !== "direct";
};
const cableNoise = (p: Params) => avCable(p) && p.cable.enabled;
const ycSeparated = (p: Params) => composite(p) && connection(p) === "composite";
/** 色差のまま受ける (コンポーネント・ダイレクト): 受像機の色復調は通らない */
const componentIn = (p: Params) => composite(p) && (connection(p) === "component" || connection(p) === "direct");
/** ダイレクト: 受像機のアナログ処理は通らない */
const directIn = (p: Params) => composite(p) && connection(p) === "direct";
/** 受像機の色復調 (副搬送波の同期・色差の検波) を使うか */
const chromaDemod = (p: Params) => composite(p) && !componentIn(p);
/** 受像機のアナログ処理 (輪郭補正・ガンマ・発振器・同期分離) を使うか */
const analogRx = (p: Params) => composite(p) && !directIn(p);
const xzDemod = (p: Params) => chromaDemod(p) && p.standard === "ntsc" && p.decoder.chroma_demod === "xz";
const comb3d = (p: Params) => ycSeparated(p) && p.decoder.yc_separation === "comb3d";

/** path → 効く条件。ここにない path は常に有効。
 *  `"camera."` のように末尾が "." のキーはそのグループ全体 (個別のキーがあればそちらも満たす必要がある) */
/** 帯の設定が効く条件。`shown` は帯が出るか */
function barsActive(path: string, of: (p: Params) => BarParams, shown: (p: Params) => boolean) {
  const blur = (p: Params) => shown(p) && of(p).fill === "blur";
  return {
    [`${path}.fill`]: shown,
    [`${path}.color`]: (p: Params) => shown(p) && of(p).fill === "color",
    ...Object.fromEntries(["blur_pct", "brightness", "saturation", "hue_deg", "color_temp"].map((k) => [`${path}.${k}`, blur])),
  };
}

const activeWhen: Record<string, (p: Params) => boolean> = {
  // MUSE
  "muse.": (p) => p.muse.enabled,
  "muse.channel_mhz": (p) => p.muse.enabled && p.muse.channel_filter,
  // DVD-Video
  "dvd.": (p) => p.dvd.enabled,
  "dvd.bitrate_kbps": (p) => p.dvd.enabled && p.dvd.rate_mode === "bitrate",
  "dvd.q": (p) => p.dvd.enabled && p.dvd.rate_mode === "fixed_q",
  "dvd.rate_control": (p) => p.dvd.enabled && p.dvd.rate_mode === "bitrate",
  "dvd.field_motion": (p) => p.dvd.enabled && p.dvd.video === "mpeg2",
  "dvd.gpu": (p) => p.dvd.enabled && p.dvd.video === "mpeg2",
  // LaserDisc
  "ld.": (p) => p.ld.enabled,
  "ld.disc.linear_velocity_mps": (p) => p.ld.enabled && p.ld.disc.disc_type === "clv",
  "ld.disc.start_picture": (p) => p.ld.enabled && p.ld.disc.disc_type === "cav",
  "ld.channel.tbc_window_us": (p) => p.ld.enabled && p.ld.channel.tbc,
  "ld.channel.doc_threshold_db": (p) => p.ld.enabled && p.ld.channel.doc,
  "ld.defects.rot_size_mm": (p) => p.ld.enabled && p.ld.defects.rot_areas > 0,
  "ld.defects.rot_severity": (p) => p.ld.enabled && p.ld.defects.rot_areas > 0,
  "ld.defects.dust_size_um": (p) => p.ld.enabled && p.ld.defects.dust > 0,
  "ld.defects.scratch_length_mm": (p) => p.ld.enabled && p.ld.defects.scratches > 0,
  "ld.defects.scratch_width_um": (p) => p.ld.enabled && p.ld.defects.scratches > 0,
  "ld.defects.scratch_radial": (p) => p.ld.enabled && p.ld.defects.scratches > 0,
  // CED
  "ced.": (p) => p.ced.enabled,
  "ced.player.defect_threshold_db": (p) => p.ced.enabled && p.ced.player.defect_correction,
  "ced.player.nlac": (p) => p.ced.enabled && p.ced.channel.audio !== "none",
  "ced.defects.dust_size_um": (p) => p.ced.enabled && p.ced.defects.dust > 0,
  "ced.defects.scratch_length_mm": (p) => p.ced.enabled && p.ced.defects.scratches > 0,
  "ced.defects.scratch_width_um": (p) => p.ced.enabled && p.ced.defects.scratches > 0,
  // Video CD
  "vcd.": (p) => p.vcd.enabled,
  // W-VHS
  "wvhs.": (p) => p.wvhs.enabled,
  "wvhs.play_temporal": (p) => p.wvhs.enabled,
  "wvhs.tbc_range_us": (p) => p.wvhs.tbc,

  // 最終画面の縦横比
  "output.aspect_mode": (p) => p.output.screen_aspect !== "native",
  ...barsActive("output.bars", (p) => p.output.bars, (p) => p.output.screen_aspect !== "native" && p.output.aspect_mode === "fit"),
  // 開いているのが映像か静止画かは設定からは分からないので、どちらかで帯が出るなら効くとみなす
  ...barsActive("source.bars", (p) => p.source.bars, (p) =>
    ["contain", "original"].includes(p.source.fit) || ["contain", "original", "pixel"].includes(p.image.fit)),

  // 入力の画質調整
  "input.": (p) => p.input.enabled,
  "input.sharpness_radius_px": (p) => p.input.sharpness !== 0,
  "input.sharpness_vertical": (p) => p.input.sharpness !== 0,
  "input.sharpness_coring": (p) => p.input.sharpness !== 0,
  "input.sharpness_limit": (p) => p.input.sharpness !== 0,

  // 撮像管カメラ
  "camera.": (p) => p.camera.enabled,
  "camera.act_level": (p) => p.camera.act,

  // タイムコード・特殊再生 (受像機へ出す映像がデッキの経路を通るとき)
  "timecode.": (p) => p.timecode.enabled,
  "timecode.drop_frame": (p) => p.standard === "ntsc" && usesTimecode(p),
  "timecode.start": (p) => usesTimecode(p),
  "timecode.margin_x": (p) => p.timecode.position !== "top" && p.timecode.position !== "bottom",
  "deck.enabled": (p) => composite(p) && analogTape(p),
  "deck.": (p) => composite(p) && analogTape(p) && p.deck.enabled,
  "deck.tape_speed": (p) => analogTape(p) && hasTapeSpeeds(p.tape.format),
  "deck.digital_still": (p) => !(p.output.connection === "direct" && p.tape.format.startsWith("betacam")),
  "deck.still_bits": (p) => p.deck.digital_still !== "off",
  "deck.auto_tracking": (p) => p.deck.tracking_shift > 0,
  "deck.auto_tracking_s": (p) => p.deck.tracking_shift > 0 && p.deck.auto_tracking,

  // OSD
  // フォントなどはタイムコードと共通
  "osd.": (p) => p.osd.enabled || p.timecode.enabled,
  "osd.mode": (p) => p.osd.enabled,
  "osd.markup": (p) => p.osd.enabled,
  "osd.font_index": (p) => /\.(ttc|otc)$/i.test(p.osd.font.trim()),
  "osd.font_dots": (p) => isFontFile(p.osd.font),
  "osd.smoothing": (p) => isFontFile(p.osd.font) || isKanjiRom(p.osd.font),
  "osd.smoothing_scale": (p) => (isFontFile(p.osd.font) || isKanjiRom(p.osd.font)) && p.osd.smoothing !== "none" && p.osd.smoothing !== "saa5050",

  // テープ (アナログ)
  "tape.": analogTape,
  "tape.luma_eq.bands": (p) => colorUnder(p) && p.tape.luma_eq.enabled,
  "tape.format": (p) => p.tape.enabled,
  // 簡易モデルでも非線形磁性体なら、搬送波と色の相互変調の計算に搬送波・低域変換の値を使う
  "tape.fm_sync_mhz": (p) => fmModel(p) || nonlinearMag(p),
  "tape.fm_white_mhz": (p) => fmModel(p) || nonlinearMag(p),
  "tape.color_under_khz": (p) => colorUnder(p) && (fmModel(p) || nonlinearMag(p)),
  "tape.color_under_level": (p) => colorUnder(p) && (fmModel(p) || nonlinearMag(p)),
  "tape.luma_model": colorUnder,
  "tape.sharpness_db": colorUnder,
  "tape.luma_eq.enabled": colorUnder,
  "tape.chroma_noise_ire": colorUnder,
  "tape.chroma_phase_noise_deg": colorUnder,
  "tape.chroma_lock_error_hz": colorUnder,
  "tape.chroma_lock_lines": (p) => colorUnder(p) && p.tape.chroma_lock_error_hz !== 0,
  "tape.modulation_noise": colorUnder,
  "tape.chroma_crosstalk": (p) => colorUnder(p) && !p.tape.format.startsWith("umatic"),
  "tape.chroma_comb": (p) => colorUnder(p) && !p.tape.format.startsWith("umatic"),
  "tape.doc_delay_samples": (p) => colorUnder(p) && p.tape.dropout_compensation,
  "tape.doc_hold_samples": (p) => colorUnder(p) && p.tape.dropout_compensation,
  "tape.doc_max_lines": docLong,
  "tape.doc_noise_bars": (p) => analogTape(p) && p.tape.dropout_compensation,
  "tape.doc_gray": docLong,
  "tape.doc_gray_ire": (p) => docLong(p) && p.tape.doc_gray,
  "tape.chroma_delay_samples": colorUnder,
  "tape.fm_channel_mhz": fmModel,
  "tape.fm_demod": (p) => colorUnder(p) && p.tape.luma_model === "fm",
  "tape.fm_noise": fmModel,
  // FM を計算するモデルではノイズ・ベアディングは伝送路から自然に出る
  "tape.luma_noise_ire": (p) => !fmModel(p),
  "tape.luma_noise_shape": (p) => !fmModel(p),
  "tape.head_loss_um": (p) => colorUnder(p) && (fmModel(p) || p.tape.luma_noise_shape === "fm"),
  "tape.nonlinear_emphasis": colorUnder,
  "tape.bearding_threshold_ire": (p) => !fmModel(p),
  "tape.bearding_strength": (p) => !fmModel(p),
  "tape.saturation_ire": (p) => colorUnder(p) && p.tape.magnetic_model === "tanh",
  "tape.rf_saturation": (p) => p.tape.magnetic_model === "tanh",
  "tape.magnetic_media": (p) => p.tape.magnetic_model === "jiles_atherton",
  "tape.rf_drive_hc": (p) => p.tape.magnetic_model === "jiles_atherton",
  "tape.ja_solver": (p) => colorUnder(p) && p.tape.magnetic_model === "jiles_atherton" && p.tape.luma_model === "fm",
  "tape.ja_oversample": (p) => colorUnder(p) && p.tape.magnetic_model === "jiles_atherton" && p.tape.luma_model === "fm",
  "audio.bias_level": (p) => p.audio.mode === "linear" && p.tape.magnetic_model === "jiles_atherton",
  "output.connection": (p) => composite(p) && connectionFree(p),
  "output.direct_sampling": directIn,

  // ベータカム
  "betacam.": betacamTape,
  "betacam.tbc_range_us": (p) => p.betacam.tbc,

  // 1 インチ Type C
  "type_c.": typeC,
  "type_c.tbc_range_us": (p) => p.type_c.tbc,
  "type_c.velocity_comp": (p) => p.type_c.tbc,
  "type_c.residual_ns": (p) => p.type_c.tbc,
  // 色も同じ搬送波に乗るので、色だけの帯域はない
  "tape.chroma_bw_khz": (p) => !typeC(p),

  // DV
  "dv.": dvTape,
  "dv.ecc_miss": (p) => p.dv.ecc,

  // 走行系・TBC (アナログのテープの再生時だけ)
  "transport.": analogTape,
  "transport.head_switch_lines": colorUnder,
  "transport.head_switch_offset": colorUnder,
  "transport.head_switch_alternate": colorUnder,
  "transport.head_switch_jitter": colorUnder,
  "transport.head_switch_noise": colorUnder,
  "transport.friction_diff": colorUnder,
  "transport.head_entry_samples": colorUnder,
  "transport.vertical_jitter": colorUnder,
  // トラッキングずれは Hi-Fi 音声のバズにも効く
  "transport.tracking_error": (p) => analogTape(p) || (p.audio.enabled && p.audio.mode === "hifi"),
  "tbc.": colorUnder,
  "tbc.window_samples": (p) => p.tbc.enabled,
  "tbc.gate_samples": (p) => p.tbc.enabled,
  "tbc.reacquire_lines": (p) => p.tbc.enabled,
  "tbc.loop_gain": (p) => p.tbc.enabled,
  "tbc.error_rate": (p) => p.tbc.enabled,
  "tbc.residual_samples": (p) => p.tbc.enabled,
  "tbc.bits": (p) => p.tbc.enabled,
  "tbc.regenerate_sync": (p) => p.tbc.enabled,

  // AV ケーブル
  "cable.enabled": avCable,
  "cable.noise_ire": cableNoise,
  "cable.hum_ire": cableNoise,
  "cable.mains_hz": (p) => cableNoise(p) && p.cable.hum_ire > 0,
  "cable.interference_ire": cableNoise,
  "cable.interference_mhz": (p) => cableNoise(p) && p.cable.interference_ire > 0,
  "cable.impulse_ire": cableNoise,
  "cable.impulse_rate": (p) => cableNoise(p) && p.cable.impulse_ire > 0,

  // RF
  "rf.": composite,
  "rf.placement": (p) => p.rf.enabled,
  "rf.snow_ire": (p) => p.rf.enabled,
  "rf.ghost_gain": (p) => p.rf.enabled,
  "rf.ghost_delay_us": (p) => p.rf.enabled,
  "rf.interference_ire": (p) => p.rf.enabled,
  "rf.interference_mhz": (p) => p.rf.enabled,
  "rf.sound_beat": (p) => p.rf.enabled,
  "rf.agc_enabled": (p) => p.rf.enabled,
  "rf.agc_mode": (p) => p.rf.enabled && p.rf.agc_enabled,
  "rf.signal_db": (p) => p.rf.enabled && p.rf.agc_enabled,
  "rf.agc_time_ms": (p) => p.rf.enabled && p.rf.agc_enabled && p.rf.agc_mode !== "manual",
  "rf.agc_range_db": (p) => p.rf.enabled && p.rf.agc_enabled && p.rf.agc_mode !== "manual",
  "rf.agc_offset_db": (p) => p.rf.enabled && p.rf.agc_enabled,
  "rf.overload_db": (p) => p.rf.enabled && p.rf.agc_enabled,
  "rf.flutter_db": (p) => p.rf.enabled && p.rf.agc_enabled,
  "rf.flutter_hz": (p) => p.rf.enabled && p.rf.agc_enabled && p.rf.flutter_db > 0,

  // エンコーダ
  "signal.": composite,
  "encoder.luma_bw_mhz": composite,
  "encoder.chroma_gain": composite,
  "encoder.burst_level_pct": composite,
  "encoder.setup": composite,
  "encoder.white_point": composite,
  "encoder.gamma": composite,
  "encoder.i_bw_mhz": (p) => composite(p) && p.standard === "ntsc",
  "encoder.q_bw_mhz": (p) => composite(p) && p.standard === "ntsc",
  "encoder.uv_bw_mhz": (p) => composite(p) && p.standard === "pal",

  // 受像機
  // DV とベータカムのダイレクト出力は受像機の処理を一切通らない
  "decoder.": (p) => composite(p) && !((dvTape(p) || betacamTape(p)) && directIn(p)),
  "decoder.yc_separation": ycSeparated,
  "decoder.chroma_bw_mhz": chromaDemod,
  "decoder.acc": chromaDemod,
  "decoder.color_killer": chromaDemod,
  "decoder.color_killer_mode": (p) => chromaDemod(p) && p.decoder.color_killer,
  "decoder.color_killer_threshold_ire": (p) =>
    chromaDemod(p) && p.decoder.color_killer && p.decoder.color_killer_mode === "amplitude",
  "decoder.burst_pll": chromaDemod,
  "decoder.hue_deg": chromaDemod,
  "decoder.luma_shelf_db": analogRx,
  "decoder.chroma_shelf_db": analogRx,
  "decoder.setup": analogRx,
  "decoder.gamma": analogRx,
  "decoder.h_pll": analogRx,
  // 発振器: 色副搬送波 VCXO は色復調を使うときだけ、水平・垂直はアナログの受像機のときだけ
  ...Object.fromEntries(
    (["chroma", "horizontal", "vertical"] as const).flatMap((osc) =>
      ["offset_ppm", "drift_ppm", "drift_time_s", "wow_ppm", "wow_hz", "flutter_ppm", "flutter_hz", "jitter_ns"].map(
        (k) => [`decoder.clocks.${osc}.${k}`, osc === "chroma" ? chromaDemod : analogRx] as const,
      ),
    ),
  ),
  "decoder.v_hold_pct": analogRx,
  "decoder.v_sync_window": analogRx,
  "decoder.v_integrator_us": analogRx,
  "decoder.vertical_position": analogRx,
  "decoder.caption_display": analogRx,
  "decoder.caption_channel": analogRx,
  "decoder.caption_font": analogRx,
  "decoder.teletext_display": analogRx,
  "decoder.teletext_program": analogRx,
  "decoder.teletext_page": analogRx,
  "decoder.teletext_reveal": analogRx,
  "decoder.teletext_font": analogRx,
  "decoder.motion_adaptive": comb3d,
  "decoder.motion_fallback": (p) => comb3d(p) && p.decoder.motion_adaptive,
  "decoder.motion_threshold_ire": (p) => comb3d(p) && p.decoder.motion_adaptive,
  "decoder.frame_buffer_bits": comb3d,
  "decoder.ynr_strength": analogTape,
  "decoder.dnr_strength": analogTape,
  "decoder.dnr_motion_threshold_ire": (p) => analogTape(p) && p.decoder.dnr_strength > 0,
  "decoder.nr_bits": (p) => analogTape(p) && p.decoder.dnr_strength > 0,
  "decoder.pal_delay_line": (p) => chromaDemod(p) && p.standard === "pal",
  "decoder.luma_shelf_mhz": (p) => analogRx(p) && p.decoder.luma_shelf_db !== 0,
  "decoder.chroma_shelf_mhz": (p) => analogRx(p) && p.decoder.chroma_shelf_db !== 0,
  "decoder.chroma_demod": (p) => chromaDemod(p) && p.standard === "ntsc",
  "decoder.narrow_bw_mhz": (p) => chromaDemod(p) && p.standard === "ntsc" && p.decoder.chroma_demod !== "iq",
  "decoder.xz_x_axis_deg": xzDemod,
  "decoder.xz_x_gain": xzDemod,
  "decoder.xz_z_axis_deg": xzDemod,
  "decoder.xz_z_gain": xzDemod,
  "decoder.xz_cathode_k": xzDemod,
  ntsc_228: (p) => p.standard === "ntsc",
  "image.pixel_phase": (p) => p.image.fit === "pixel",
  "output.deinterlace_params.weave_temporal_weight_pct": (p) => p.output.deinterlace === "weave",
  "output.deinterlace_params.bob_blend_pct": (p) => p.output.deinterlace === "bob",
  "output.deinterlace_params.single_field_parity": (p) => p.output.deinterlace === "single_field",
  "output.deinterlace_params.blend_strength_pct": (p) => p.output.deinterlace === "blend",
  "output.deinterlace_params.motion_adaptive_threshold": (p) => p.output.deinterlace === "motion_adaptive_blend",
  "output.deinterlace_params.motion_adaptive_blend_pct": (p) => p.output.deinterlace === "motion_adaptive_blend",
  "output.deinterlace_params.yadif_motion_threshold": (p) => p.output.deinterlace === "yadif",
  "output.deinterlace_params.yadif_search_radius": (p) => p.output.deinterlace === "yadif",
  "output.deinterlace_params.yadif_temporal_weight_pct": (p) => p.output.deinterlace === "yadif",
  "output.deinterlace_params.qtgmc_block_size": (p) => p.output.deinterlace === "qtgmc",
  "output.deinterlace_params.qtgmc_search_radius": (p) => p.output.deinterlace === "qtgmc",
  "output.deinterlace_params.qtgmc_temporal_weight_pct": (p) => p.output.deinterlace === "qtgmc",
  "output.deinterlace_params.qtgmc_sharpness_pct": (p) => p.output.deinterlace === "qtgmc",

  // キャプチャ
  "capture.": (p) => p.capture.enabled,
  "capture.bitrate_kbps": (p) => p.capture.codec,
  "capture.codec_type": (p) => p.capture.codec,
  "capture.gop": (p) => p.capture.codec && p.capture.codec_type !== "mjpeg",
  "capture.motion_search": (p) => p.capture.codec && p.capture.codec_type !== "mjpeg",
  "capture.rate_control": (p) => p.capture.codec,

  // 音声
  "audio.": (p) => p.audio.enabled,
  // アナログ回路の項目 (デジタル音声では使わない)
  "audio.warmth": (p) => p.audio.mode !== "digital",
  "audio.wow_pct": (p) => p.audio.mode !== "digital",
  "audio.flutter_pct": (p) => p.audio.mode !== "digital",
  "audio.dropout_rate": (p) => p.audio.mode !== "digital" && !p.audio.video_sync,
  "audio.video_sync": (p) => p.audio.mode !== "digital",
  "audio.rf_sync": (p) => p.rf.enabled,
  "audio.hum_db": (p) => p.audio.mode !== "digital",
  "audio.hum_hz": (p) => p.audio.mode !== "digital",
  "audio.digital_adpcm": (p) => p.audio.mode === "digital",
  "audio.digital_adpcm_bits": (p) => p.audio.mode === "digital" && p.audio.digital_adpcm,
  "audio.digital_error_rate": (p) => p.audio.mode === "digital",
  "audio.digital_burst_ms": (p) => p.audio.mode === "digital",
  "audio.digital_frame_ms": (p) => p.audio.mode === "digital",
  "audio.digital_mute": (p) => p.audio.mode === "digital",
  "audio.digital_repeat": (p) => p.audio.mode === "digital",
  "audio.digital_noise": (p) => p.audio.mode === "digital",
  "audio.low_cut_hz": (p) => p.audio.mode === "linear",
  "audio.high_cut_hz": (p) => p.audio.mode === "linear",
  "audio.tape_speed": (p) => p.audio.mode === "linear",
  "audio.head_gap_um": (p) => p.audio.mode === "linear",
  "audio.head_spacing_um": (p) => p.audio.mode === "linear",
  "audio.hiss_db": (p) => p.audio.mode === "linear",
  "audio.hiss_color": (p) => p.audio.mode === "linear",
  "audio.hifi_buzz": (p) => p.audio.mode === "hifi",
  "audio.hifi_rf_noise_db": (p) => p.audio.mode === "hifi",
  "audio.hifi_preemphasis_us": (p) => p.audio.mode === "hifi",
  "audio.hifi_deviation_khz": (p) => p.audio.mode === "hifi",
  "audio.hifi_compand": (p) => p.audio.mode === "hifi",
};

/** タイムコードの値を使うところがあるか (表示、OSD の要素、VITC) */
function usesTimecode(p: Params): boolean {
  return p.timecode.enabled || p.osd.enabled || (p.vbi.enabled && p.vbi.vitc);
}

/** グループ全体の条件 ("camera." など) を掛けない path (グループのオン・オフ自体のスイッチなど) */
const ignoreGroup = new Set([
  "muse.enabled",
  "dvd.enabled",
  "ld.enabled",
  "ced.enabled",
  "vcd.enabled",
  "wvhs.enabled",
  "input.enabled",
  "camera.enabled",
  "osd.enabled",
  "timecode.enabled",
  "timecode.drop_frame",
  "timecode.start",
  "deck.enabled",
  "deck.blue_back",
  "deck.tape_speed",
  "tape.enabled",
  "tape.format",
  "transport.tracking_error",
  "capture.enabled",
  "audio.enabled",
]);

/** ハイビジョン (MUSE / W-VHS) の経路を通しているときにも効くパラメータ */
const museRelevant = (path: string) =>
  path.startsWith("muse.") ||
  path.startsWith("wvhs.") ||
  path.startsWith("input.") ||
  path.startsWith("image.") ||
  path.startsWith("source.") ||
  path.startsWith("audio.") ||
  path.startsWith("crt.") ||
  path === "deck.blue_back" ||
  path === "output.screen_aspect" ||
  path === "output.aspect_mode" ||
  path.startsWith("output.bars.");

/** 今の設定でそのコントロールが効くか */
export function isActive(p: Params, path: string): boolean {
  if ((p.muse?.enabled || p.wvhs?.enabled) && !museRelevant(path)) return false;
  const dot = path.indexOf(".");
  if (dot > 0 && !ignoreGroup.has(path)) {
    const group = activeWhen[path.slice(0, dot + 1)];
    if (group && !group(p)) return false;
  }
  const own = activeWhen[path];
  return own ? own(p) : true;
}

export function getPath(obj: any, path: string): any {
  return path.split(".").reduce((o, k) => o?.[k], obj);
}

export function setPath(obj: any, path: string, value: any) {
  const keys = path.split(".");
  const last = keys.pop()!;
  const target = keys.reduce((o, k) => o[k], obj);
  target[last] = value;
}

/** DVD-Video の映像コーデックごとの規格上限ビットレート [kbps] */
const dvdCodecBitrateKbps: Record<Params["dvd"]["video"], number> = { mpeg2: 9800, mpeg1: 1856 };

/** DVD-Video のコーデックを選び直したとき、目標ビットレートを規格の上限に合わせる */
export function setDvdCodec(p: Params, video: Params["dvd"]["video"]) {
  p.dvd.video = video;
  p.dvd.bitrate_kbps = dvdCodecBitrateKbps[video];
}

export type Setup = "auto" | "ire7_5" | "ire0";
export type WhitePoint = "d65" | "d93";
export type MagneticMedia = "cobalt" | "high_cobalt" | "metal_particle" | "ferric_audio";
export type DeepPartial<T> = { [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K] };

// テープのフォーマットごとの値。NTSC / PAL で搬送波・低域変換周波数が違うものは方式で分ける。
// 数値は各規格の公称値 (搬送波はシンクチップ〜ホワイトピーク)。再生伝送路の帯域は画質の目安として決めた値
type FormatSpec = {
  fm: { ntsc: [number, number]; pal: [number, number] };
  colorUnder: { ntsc: number; pal: number };
  lumaBw: number;
  channel: number;
  /// ビデオヘッドの書き込み速度 [m/s] (ドラム径と回転数で決まる)
  speed: { ntsc: number; pal: number };
  /// 標準のテープの磁性体
  media: MagneticMedia;
  noise: number;
  connection: Connection;
  /// 記録する前の輝度の帯域 [MHz]。省くとテレビ方式の値 (standardDiffs)
  inputBw?: number;
  extra?: DeepPartial<Params>;
};
// DV 方式のフォーマットの値。デッキのアナログ出力は S 映像が普通
// (DV はコンポジット信号を通すかどうかで FireWire / アナログ出力を選ぶので、その設定には触れない)
const digitalSpecs: Record<DigitalFormat, DeepPartial<Params>> = {
  dv: { dv: { burst_rate: 0, noise_rate: 0 } },
  // Hi8 のテープ (蒸着テープが多い) は傷・ドロップアウトが出やすい
  digital8: { dv: { burst_rate: 0.3, noise_rate: 0.5 } },
};

// 欠落 (dropout_*) の長さは、テープ上でトラックの幅の約 3 倍 (VHS の SP・EP の実測の比、docs/artifact-realism.md) を
// サンプルに直したもの。発生率は、欠ける量が方式どうしで釣り合うように決めた
// 家庭用の方式の雑音 (noise) は、VHS を市販の SP テープ 1 本の実測に合わせ、ほかは VHS との比で決めた (実測はない)
/** TBC を内蔵する業務用デッキの補償: ノイズバーも前のラインと灰色で埋める (docs/vcr-dropout-compensation.md) */
const studioDoc = { doc_noise_bars: true, doc_gray: true, doc_max_lines: 8 };

const vhsSpec: FormatSpec = {
  fm: { ntsc: [3.4, 4.4], pal: [3.8, 4.8] }, colorUnder: { ntsc: 629, pal: 627 },
  lumaBw: 3.0, channel: 5.5, noise: 0.022, connection: "composite", speed: { ntsc: 5.8, pal: 4.85 }, media: "cobalt",
};
const svhsSpec: FormatSpec = {
  fm: { ntsc: [5.4, 7.0], pal: [5.4, 7.0] }, colorUnder: { ntsc: 629, pal: 627 },
  lumaBw: 5.0, channel: 8.5, noise: 0.0175, connection: "s_video", speed: { ntsc: 5.8, pal: 4.85 }, media: "high_cobalt",
};
const hi8Spec: FormatSpec = {
  fm: { ntsc: [5.7, 7.7], pal: [5.7, 7.7] }, colorUnder: { ntsc: 743, pal: 732 },
  lumaBw: 4.8, channel: 9.5, noise: 0.0175, connection: "s_video", speed: { ntsc: 3.75, pal: 3.12 }, media: "metal_particle",
  extra: { tape: { dropout_rate: 0.00095, dropout_length: 200 } },
};

const formatSpecs: Record<Exclude<TapeFormat, "custom" | DigitalFormat>, FormatSpec> = {
  vhs: vhsSpec,
  svhs: svhsSpec,
  // トラックは VHS と同じ。小径ドラムの違いは rarvs-ntsc がフォーマットから決める (docs/hi8-xr-vhs-c.md)
  vhs_c: vhsSpec,
  svhs_c: svhsSpec,
  beta: {
    fm: { ntsc: [3.6, 4.8], pal: [3.8, 5.2] }, colorUnder: { ntsc: 688, pal: 685 },
    lumaBw: 3.2, channel: 6.0, noise: 0.022, connection: "composite", speed: { ntsc: 6.9, pal: 5.83 }, media: "cobalt",
    extra: { tape: { dropout_rate: 0.00054, dropout_length: 200 } },
  },
  super_beta: {
    fm: { ntsc: [4.4, 5.6], pal: [4.4, 5.6] }, colorUnder: { ntsc: 688, pal: 685 },
    lumaBw: 3.8, channel: 7.0, noise: 0.02, connection: "composite", speed: { ntsc: 6.9, pal: 5.83 }, media: "cobalt",
    extra: { tape: { dropout_rate: 0.00054, dropout_length: 200 } },
  },
  video8: {
    fm: { ntsc: [4.2, 5.4], pal: [4.2, 5.4] }, colorUnder: { ntsc: 743, pal: 732 },
    lumaBw: 3.0, channel: 6.5, noise: 0.022, connection: "composite", speed: { ntsc: 3.75, pal: 3.12 }, media: "metal_particle",
    // 薄いメタル (蒸着) テープはドロップアウトが多い
    extra: { tape: { dropout_rate: 0.00095, dropout_length: 200 } },
  },
  hi8: hi8Spec,
  // 帯域は水平解像度 400 → 440 本の比。カメラの中の信号をそのまま記録するので、放送の帯域では切らない (docs/hi8-xr-vhs-c.md)
  hi8_xr: { ...hi8Spec, lumaBw: 5.3, inputBw: 6.0 },
  // 輝度と色差が別のトラックなので低域変換はない (colorUnder はベータの値のまま使わない)。
  // 帯域と雑音は EBU I18-1992 の受け渡し時の性能に合わせた値 (docs/betacam.md)
  betacam: {
    fm: { ntsc: [4.4, 6.4], pal: [4.4, 6.4] }, colorUnder: { ntsc: 688, pal: 685 },
    lumaBw: 4.1, channel: 10.5, noise: 0.0075, connection: "component", speed: { ntsc: 6.9, pal: 5.75 }, media: "cobalt",
    extra: { tape: { chroma_bw_khz: 1500, dropout_rate: 0.00011, dropout_length: 500, ...studioDoc }, betacam: { c_fm_low_mhz: 4.0, c_fm_high_mhz: 5.7 } },
  },
  betacam_sp: {
    fm: { ntsc: [6.8, 8.8], pal: [6.8, 8.8] }, colorUnder: { ntsc: 688, pal: 685 },
    lumaBw: 5.5, channel: 14, noise: 0.0045, connection: "component", speed: { ntsc: 6.9, pal: 5.75 }, media: "metal_particle",
    extra: { tape: { chroma_bw_khz: 2000, dropout_rate: 0.00005, dropout_length: 500, ...studioDoc }, betacam: { c_fm_low_mhz: 5.6, c_fm_high_mhz: 7.3 } },
  },
  // 帯域と雑音は、水平解像度 250 / 330 本・S/N 46 dB の公称値に合わせた (docs/umatic.md)
  umatic: {
    fm: { ntsc: [3.8, 5.4], pal: [3.8, 5.4] }, colorUnder: { ntsc: 688, pal: 686 },
    lumaBw: 3.1, channel: 8, noise: 0.01, connection: "composite", speed: { ntsc: 10.26, pal: 8.54 }, media: "cobalt",
    extra: { tape: { chroma_noise_ire: 0.4, chroma_phase_noise_deg: 1, dropout_rate: 0.00022 } },
  },
  umatic_sp: {
    fm: { ntsc: [5.4, 7.0], pal: [5.6, 7.2] }, colorUnder: { ntsc: 688, pal: 984 },
    lumaBw: 4.1, channel: 11, noise: 0.009, connection: "composite", speed: { ntsc: 10.26, pal: 8.54 }, media: "high_cobalt",
    // 搬送波が高いと飽和の高調波が標本化で折り返すので、飽和を弱くする
    extra: { tape: { chroma_noise_ire: 0.4, chroma_phase_noise_deg: 1, rf_saturation: 3, dropout_rate: 0.00014 } },
  },
  // コンポジット信号ごと記録するので低域変換はない。lumaBw は副搬送波を含む信号全体の帯域 (docs/type-c.md)
  type_c: {
    fm: { ntsc: [7.06, 10.0], pal: [7.16, 8.9] }, colorUnder: { ntsc: 688, pal: 685 },
    lumaBw: 5.5, channel: 16, noise: 0.007, connection: "composite", speed: { ntsc: 25.59, pal: 21.39 }, media: "cobalt",
    extra: { tape: { emphasis_db: 8, emphasis_mhz: 0.42, white_clip_ire: 250, dropout_rate: 0.00008, dropout_length: 200, ...studioDoc } },
  },
};

export type TapeSpeed = Params["deck"]["tape_speed"];

/** SP・LP・EP を選べるフォーマットか (業務用のアナログは 1 つの速度だけ。DV 方式の速度は計算しない) */
export function hasTapeSpeeds(format: TapeFormat): boolean {
  return !isDigitalFormat(format) && !isBetacamFormat(format) && !isDirectCompositeFormat(format) && !format.startsWith("umatic");
}

/** 録画時のテープ速度で変わる値。`tape` はフォーマットの SP の値に対する倍率 */
type SpeedSpec = {
  tape: { luma_bw_mhz: number; chroma_bw_khz: number; chroma_phase_noise_deg: number; dropout_rate: number; dropout_length: number };
  transport: { jitter_samples: number; head_switch_offset: number };
  audio: { tape_speed: number; hiss_db: number; wow_pct: number; flutter_pct: number };
};
// SP は rarvs-ntsc / rarvs-fx の既定値。LP は実測がないので SP と EP の間に置いた値
const speedSpecs: Record<TapeSpeed, SpeedSpec> = {
  sp: {
    tape: { luma_bw_mhz: 1, chroma_bw_khz: 1, chroma_phase_noise_deg: 1, dropout_rate: 1, dropout_length: 1 },
    transport: { jitter_samples: 0.4, head_switch_offset: 10 },
    audio: { tape_speed: 1, hiss_db: -52, wow_pct: 0.12, flutter_pct: 0.08 },
  },
  lp: {
    tape: { luma_bw_mhz: 0.87, chroma_bw_khz: 0.85, chroma_phase_noise_deg: 1.5, dropout_rate: 2.2, dropout_length: 0.6 },
    transport: { jitter_samples: 0.6, head_switch_offset: 13 },
    audio: { tape_speed: 0.5, hiss_db: -49, wow_pct: 0.16, flutter_pct: 0.1 },
  },
  ep: {
    tape: { luma_bw_mhz: 2.2 / 3, chroma_bw_khz: 0.7, chroma_phase_noise_deg: 2, dropout_rate: 125 / 28, dropout_length: 0.4 },
    transport: { jitter_samples: 0.8, head_switch_offset: 16 },
    audio: { tape_speed: 0.333, hiss_db: -46, wow_pct: 0.2, flutter_pct: 0.12 },
  },
};

/** フォーマットの SP の値 `tape` を、その速度の値にしたもの (速度で変わる値だけ) */
function speedTape(tape: DeepPartial<Params["tape"]>, speed: TapeSpeed): DeepPartial<Params["tape"]> {
  const scaled = Object.entries(speedSpecs[speed].tape).map(([k, m]) => [k, Number(((tape as any)[k] * m).toPrecision(4))]);
  return Object.fromEntries(scaled);
}

/// 録画時のテープ速度に合わせる値。映像・走行・音声をまとめて返す (カスタムの映像の帯域などは変えない)
export function speedDiff(format: TapeFormat, standard: Standard, speed: TapeSpeed): DeepPartial<Params> {
  const { transport, audio } = speedSpecs[speed];
  const diff: DeepPartial<Params> = { deck: { tape_speed: speed }, transport: { ...transport }, audio: { ...audio } };
  if (format !== "custom" && hasTapeSpeeds(format)) diff.tape = speedTape(formatDiff(format, standard).tape!, speed);
  return diff;
}

/// 録画時のテープ速度を変え、速度で決まる値を設定し直す
export function setTapeSpeed(p: Params, speed: TapeSpeed): Params {
  return applyDiff(p, speedDiff(p.tape.format, p.standard, speed));
}

/// フォーマットに合わせる値 (カスタムは何も変えない)。テープの速度は SP。
/// `full` = false なら、テレビ方式で変わる値 (搬送波周波数・低域変換周波数) だけを返す
export function formatDiff(format: TapeFormat, standard: Standard, full = true): DeepPartial<Params> {
  if (format === "custom") return { tape: { format } };
  if (isDigitalFormat(format)) {
    // テレビ方式で変わる値はない (720×480 4:1:1 / 720×576 4:2:0 は rarvs-ntsc が方式から決める)
    if (!full) return { tape: { format } };
    return { tape: { format }, output: { connection: "s_video" }, ...digitalSpecs[format] };
  }
  const f = formatSpecs[format];
  const [sync, white] = f.fm[standard];
  const input: DeepPartial<Params> = f.inputBw ? { encoder: { luma_bw_mhz: f.inputBw } } : {};
  if (!full) return { ...input, tape: { fm_sync_mhz: sync, fm_white_mhz: white, color_under_khz: f.colorUnder[standard], writing_speed_mps: f.speed[standard] } };
  return applyDiff(
    {
      ...input,
      tape: {
        format, luma_model: "fm", fm_sync_mhz: sync, fm_white_mhz: white, fm_channel_mhz: f.channel,
        fm_noise: f.noise, color_under_khz: f.colorUnder[standard], luma_bw_mhz: f.lumaBw,
        writing_speed_mps: f.speed[standard], magnetic_media: f.media,
        chroma_bw_khz: 500, dropout_rate: 0.00028, dropout_length: 400,
        doc_noise_bars: false, doc_gray: false, doc_max_lines: 20,
        // 一部のフォーマットだけが変える値 (選び直したときに残らないよう、ここで家庭用の値に戻す)
        emphasis_db: 10, emphasis_mhz: 0.6, white_clip_ire: 150, chroma_noise_ire: 1, chroma_phase_noise_deg: 3, rf_saturation: 1.5,
      },
      output: { connection: f.connection },
    },
    f.extra ?? {},
  );
}

/// テレビ方式とテープのフォーマットに合わせて値を設定し直す。
/// `fullFormat` = false (方式だけを変えたとき) は、フォーマットの値のうち方式で変わるものだけ合わせる。
/// 録画時のテープ速度は保つ (速度を選べないフォーマットにしたときは SP に戻す)
export function retarget(p: Params, standard: Standard, format: TapeFormat, fullFormat = true): Params {
  const next = applyDiff(applyDiff(p, standardDiffs[standard]), formatDiff(format, standard, fullFormat));
  const speed = p.deck.tape_speed;
  if (!fullFormat || speed === "sp") return next;
  if (!hasTapeSpeeds(format)) return setTapeSpeed(next, "sp");
  if (format !== "custom") Object.assign(next.tape, speedTape(next.tape, speed));
  return next;
}

// テレビ方式を切り替えたときに合わせる値 (その方式で一般的な値)
export const standardDiffs: Record<Standard, DeepPartial<Params>> = {
  ntsc: { standard: "ntsc", encoder: { luma_bw_mhz: 4.2 } },
  pal: { standard: "pal", encoder: { luma_bw_mhz: 5.0 }, audio: { hum_hz: 50 } },
};

export function applyDiff(base: any, diff: any): any {
  const out = structuredClone(base);
  const rec = (o: any, d: any) => {
    for (const [k, v] of Object.entries(d)) {
      if (v && typeof v === "object" && !Array.isArray(v)) rec((o[k] ??= {}), v);
      else o[k] = v;
    }
  };
  rec(out, diff);
  return out;
}
