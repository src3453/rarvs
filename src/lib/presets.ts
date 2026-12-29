// 組み込みプリセット。目的 (ファウンドフッテージ・古いカメラなど) と映像フォーマットでカテゴリに分ける。
// 名前・説明の英訳は i18n/en.ts の presets / presetNotes / presetCategories (キーは日本語)。

import { standardDiffs, type DeepPartial, type Params } from "#lib/params.ts";

export type Preset = {
  name: string;
  /** 一覧で名前の下に出す説明 */
  note: string;
  /** イマーシブモードの OSD 用の短い名前 (内蔵フォントにある文字だけ、12 文字まで) */
  osd: { ja: string; en: string };
  /** 既定値からの差分。テレビ方式・テープのフォーマットも指定がなければ既定値 */
  diff: DeepPartial<Params>;
};

export type PresetCategory = {
  name: string;
  /** OSD 用の短い名前 (16 文字まで) */
  osd: { ja: string; en: string };
  presets: Preset[];
};

/** 家庭用ビデオカメラの画作り: 横方向だけの太い輪郭強調と、濃いめの色 */
const camcorderLook = {
  enabled: true, blur_px: 0.8, sharpness: 1.6, sharpness_radius_px: 1.6, sharpness_vertical: 0.4,
  sharpness_coring: 0.01, sharpness_limit: 0.18, contrast: 1.08, saturation: 1.15, color_temp: 0.12,
};

/** 内蔵マイクの自動録音レベル */
const camcorderAudio = { mono: true, agc: 0.6, low_cut_hz: 120 };

/** 傷んだ DV テープ: 左右の端が読めずに残る古い絵、細かい絵柄に乗る縞、読めない区間、目詰まり */
const wornDv = { noise_rate: 3, noise_length: 30, noise_density: 0.08, ecc_miss: 0, edge_loss: 0.12, burst_rate: 0.5, head_clog_rate: 1 };

const wide: DeepPartial<Params> = { output: { screen_aspect: "sixteen_nine" } };

export const presetCategories: PresetCategory[] = [
  {
    name: "ファウンドフッテージ・ホラー",
    osd: { ja: "ﾌｧｳﾝﾄﾞ ﾌｯﾃｰｼﾞ", en: "FOUND FOOTAGE" },
    presets: [
      {
        name: "行方不明の学生が残した Hi8",
        note: "90 年代の手持ち Hi8。色は浅く、ときどきドロップアウトが走る",
        osd: { ja: "ｶﾞｸｾｲ ﾉ Hi8", en: "HI8 STUDENT" },
        diff: {
          input: { ...camcorderLook, contrast: 1.15, saturation: 0.8, color_temp: 0.05 },
          tape: { format: "hi8", fm_noise: 0.035, dropout_rate: 0.0025, dropout_length: 300, crease_rate: 1 },
          transport: { jitter_samples: 0.7, vertical_jitter: 0.15 },
          audio: { ...camcorderAudio, hiss_db: -46, dropout_rate: 0.2 },
        },
      },
      {
        name: "投稿された心霊ビデオ",
        note: "家庭用カメラの VHS をダビングして送られてきたテープ。にじみと色ノイズが多い",
        osd: { ja: "ｼﾝﾚｲ ﾋﾞﾃﾞｵ", en: "GHOST VIDEO" },
        diff: {
          input: { ...camcorderLook, saturation: 0.9, color_temp: 0 },
          tape: { luma_bw_mhz: 2.5, luma_noise_ire: 3.5, chroma_bw_khz: 380, chroma_noise_ire: 2.5, chroma_phase_noise_deg: 6, dropout_rate: 0.0007, crease_rate: 1 },
          transport: { jitter_samples: 0.7, head_switch_lines: 7, head_switch_offset: 14 },
          audio: { ...camcorderAudio, hiss_db: -45, high_cut_hz: 7500 },
          dubs: 1,
        },
      },
      {
        name: "呪いのビデオ",
        note: "何人もの手でダビングされ、色が抜けて同期も崩れかけたテープ",
        osd: { ja: "ﾉﾛｲ ﾉ ﾋﾞﾃﾞｵ", en: "CURSED TAPE" },
        diff: {
          input: { enabled: true, saturation: 0.25, contrast: 1.2, brightness: -0.03 },
          tape: { luma_bw_mhz: 2.4, luma_noise_ire: 4, chroma_bw_khz: 300, chroma_noise_ire: 2, chroma_phase_noise_deg: 8, dropout_rate: 0.00155, dropout_length: 500, crease_rate: 3, head_clog_rate: 1 },
          transport: { jitter_samples: 0.9, wow_samples: 1, head_switch_lines: 8, head_switch_offset: 18, skew_samples: 5, tracking_error: 0.15, vertical_jitter: 0.3 },
          audio: { mono: true, high_cut_hz: 5500, hiss_db: -40, wow_pct: 0.4, flutter_pct: 0.2, dropout_rate: 0.5, drive_db: 4, hum_db: -56 },
          dubs: 3,
        },
      },
      {
        name: "廃屋で見つかったテープ",
        note: "湿気と汚れで傷み、ノイズバー・しわ・目詰まりで映像が途切れる",
        osd: { ja: "ﾊｲｵｸ ﾉ ﾃｰﾌﾟ", en: "ROTTEN TAPE" },
        diff: {
          tape: { luma_bw_mhz: 1.8, luma_noise_ire: 8, chroma_bw_khz: 260, chroma_noise_ire: 6, chroma_phase_noise_deg: 14, saturation_ire: 20, dropout_rate: 0.008, dropout_length: 700, crease_rate: 8, crease_fields: 30, head_clog_rate: 4 },
          transport: { jitter_samples: 2, wow_samples: 3, head_switch_lines: 10, head_switch_offset: 24, skew_samples: 10, tracking_error: 0.5, vertical_jitter: 0.8 },
          audio: { high_cut_hz: 5000, hiss_db: -38, wow_pct: 0.6, flutter_pct: 0.3, dropout_rate: 1, drive_db: 5 },
        },
      },
      {
        name: "防犯カメラの録画",
        note: "白黒カメラを使い回しの VHS に録画。日時の代わりにタイムコードが焼き込まれる",
        osd: { ja: "ﾎﾞｳﾊﾝ ｶﾒﾗ", en: "CCTV" },
        diff: {
          input: { enabled: true, blur_px: 1.2, saturation: 0, contrast: 1.2, sharpness: 0.8, sharpness_radius_px: 1.5 },
          encoder: { chroma_gain: 0, burst_level_pct: 0 },
          tape: { luma_bw_mhz: 2.0, luma_noise_ire: 5, dropout_rate: 0.00195, dropout_length: 500, crease_rate: 2 },
          transport: { jitter_samples: 1, head_switch_lines: 8, head_switch_offset: 18, tracking_error: 0.12 },
          audio: { enabled: false },
          timecode: { enabled: true, burn: true, format: "CAM 01  {hh}:{mm}:{ss}", position: "top_left" },
        },
      },
      {
        name: "暗視カメラの記録",
        note: "暗がりを増感した白黒映像を MiniDV に記録。ざらつきと残像、わずかなブロックノイズ",
        osd: { ja: "ｱﾝｼ ｶﾒﾗ", en: "NIGHT VISION" },
        diff: {
          input: { enabled: true, blur_px: 1, saturation: 0, contrast: 1.35, gamma: 1.2 },
          camera: { enabled: true, noise_pct: 5, photo_lag: 0.35, photo_lag_fields: 6, shading: 0.35, mismatch: 0, registration_px: 0, crosstalk: 0, beam_current: 1.5 },
          encoder: { enabled: false },
          tape: { format: "dv" },
          dv: { noise_rate: 0.5, noise_length: 20, noise_density: 0.06, ecc_miss: 0 },
          audio: { enabled: true, mode: "digital", digital_error_rate: 0.1 },
        },
      },
      {
        name: "ネットに流出した謎の動画",
        note: "古い VHS を安いキャプチャ機器で取り込み、低ビットレートで公開したもの",
        osd: { ja: "ﾅｿﾞ ﾉ ﾄﾞｳｶﾞ", en: "LEAKED CLIP" },
        diff: {
          input: { enabled: true, saturation: 0.7 },
          tape: { luma_bw_mhz: 2.3, luma_noise_ire: 4, chroma_bw_khz: 350, chroma_noise_ire: 3, dropout_rate: 0.00115 },
          transport: { jitter_samples: 1, head_switch_lines: 8, head_switch_offset: 18, tracking_error: 0.15, vertical_jitter: 0.3 },
          capture: { enabled: true, levels: "washed_out", bitrate_kbps: 500, gop: 60, rate_control: 0.8, frame_drop_rate: 0.03 },
          audio: { agc: 0.8, sample_rate_hz: 22000, mono: true, codec_kbps: 32, hum_db: -56 },
        },
      },
    ],
  },
  {
    name: "家庭用ビデオカメラ",
    osd: { ja: "ｶﾃｲﾖｳ ｶﾒﾗ", en: "CAMCORDER" },
    presets: [
      {
        name: "80 年代初めのビジコンカメラ + VHS",
        note: "単管式の初期のカラーカメラ。残像と色ずれが大きく、暗いところがざらつく",
        osd: { ja: "80s ﾋﾞｼﾞｺﾝ", en: "80S VIDICON" },
        diff: {
          camera: {
            enabled: true, target_gamma: 0.65, camera_gamma: 0.68, capacitive_lag: 0.35, photo_lag: 0.3, photo_lag_fields: 12,
            beam_current: 1.4, dark_current: 0.02, burn_rate: 0.15, burn_recovery: 0.03, registration_px: 1.2, mismatch: 0.45,
            resolution_px: 1.2, noise_pct: 2, amp_drive: 0.7, crosstalk: 0.06, flare: 0.04, shading: 0.15,
          },
          audio: camcorderAudio,
        },
      },
      {
        name: "80 年代のベータ一体型カメラ",
        note: "撮像管を使ったカメラ一体型ベータ。やわらかい画に薄い残像が付く",
        osd: { ja: "80s ﾍﾞｰﾀ ｶﾒﾗ", en: "80S BETA CAM" },
        diff: {
          camera: {
            enabled: true, target_gamma: 0.9, camera_gamma: 0.5, capacitive_lag: 0.18, photo_lag: 0.1, photo_lag_fields: 8,
            registration_px: 0.8, mismatch: 0.3, resolution_px: 1.1, noise_pct: 1.5, burn_rate: 0.08, shading: 0.12,
          },
          tape: { format: "beta", fm_noise: 0.0265 },
          audio: camcorderAudio,
        },
      },
      {
        name: "80 年代後半の 8 ミリビデオ",
        note: "Video8 の小型カメラ。解像度は低く、色が濃く、ドロップアウトが出やすい",
        osd: { ja: "80s 8mm", en: "80S VIDEO8" },
        diff: {
          input: { ...camcorderLook, blur_px: 1.1, saturation: 1.2, color_temp: 0.18 },
          tape: { format: "video8", fm_noise: 0.0265, dropout_rate: 0.0015 },
          audio: { ...camcorderAudio, mode: "hifi", high_cut_hz: 15000 },
        },
      },
      {
        name: "90 年代の VHS-C ホームビデオ",
        note: "運動会や旅行の定番。強い輪郭強調と暖かい色",
        osd: { ja: "90s VHS-C", en: "90S VHS-C" },
        diff: { input: camcorderLook, tape: { format: "vhs_c" }, audio: camcorderAudio },
      },
      {
        name: "90 年代の S-VHS-C",
        note: "VHS-C の高画質版。細部は Hi8 に近い",
        osd: { ja: "90s S-VHS-C", en: "90S S-VHS-C" },
        diff: {
          input: { ...camcorderLook, blur_px: 0.6, sharpness: 1.3 },
          tape: { format: "svhs_c" },
          audio: camcorderAudio,
        },
      },
      {
        name: "90 年代の Hi8",
        note: "高画質タイプの 8 ミリ。VHS より細部が残り、色のにじみも少ない",
        osd: { ja: "90s Hi8", en: "90S HI8" },
        diff: {
          input: { ...camcorderLook, blur_px: 0.6, sharpness: 1.3, color_temp: 0.05 },
          tape: { format: "hi8" },
          audio: { agc: 0.5, mode: "hifi" },
        },
      },
      {
        name: "2000 年前後の Hi8 XR",
        note: "アナログ 8 ミリの最後の世代。Hi8 よりもう少し細かい",
        osd: { ja: "Hi8 XR", en: "HI8 XR" },
        diff: {
          input: { ...camcorderLook, blur_px: 0.4, sharpness: 1.3, color_temp: 0.02 },
          tape: { format: "hi8_xr" },
          audio: { agc: 0.5, mode: "hifi" },
        },
      },
      {
        name: "2000 年代の MiniDV",
        note: "デジタル時代の家庭用カメラ。くっきりした輪郭と DV 特有の色のにじみ",
        osd: { ja: "2000s MiniDV", en: "2000S MINIDV" },
        diff: {
          input: { ...camcorderLook, blur_px: 0.4, sharpness: 1.4, sharpness_radius_px: 1, color_temp: 0 },
          tape: { format: "dv" },
          encoder: { enabled: false },
          audio: { enabled: false },
        },
      },
      {
        name: "2000 年代の Digital8",
        note: "8 ミリテープに DV 方式で記録。画は MiniDV と同じだがテープの傷でブロックが欠ける",
        osd: { ja: "Digital8", en: "DIGITAL8" },
        diff: {
          input: { ...camcorderLook, blur_px: 0.6, sharpness: 1.3, color_temp: 0.05 },
          tape: { format: "digital8" },
          encoder: { enabled: false },
          audio: { enabled: false },
        },
      },
    ],
  },
  {
    name: "放送用・スタジオカメラ",
    osd: { ja: "ﾎｳｿｳﾖｳ ｶﾒﾗ", en: "STUDIO CAMERA" },
    presets: [
      {
        name: "60 年代の白黒テレビ中継",
        note: "白黒の撮像管カメラの生中継。強い残像と明るい部分の尾引き、ゴーストのある受信",
        osd: { ja: "60s ｼﾛｸﾛ", en: "60S B/W LIVE" },
        diff: {
          input: { enabled: true, saturation: 0, contrast: 1.1 },
          camera: {
            enabled: true, target_gamma: 0.75, camera_gamma: 0.6, capacitive_lag: 0.3, photo_lag: 0.3, photo_lag_fields: 10,
            beam_current: 1.3, registration_px: 0, mismatch: 0, crosstalk: 0, resolution_px: 1.3, noise_pct: 2, flare: 0.06,
            shading: 0.2, burn_rate: 0.12, aperture: 1.1,
          },
          encoder: { chroma_gain: 0, burst_level_pct: 0 },
          tape: { enabled: false },
          rf: { enabled: true, placement: "after_tape", snow_ire: 4, ghost_gain: 0.15 },
          audio: { enabled: false },
        },
      },
      {
        name: "70 年代のスタジオ (プランビコン 3 管)",
        note: "歌番組やドラマの放送用カメラ。残像は少なく、照明の反射に尾を引きにくい",
        osd: { ja: "70s ｽﾀｼﾞｵ", en: "70S STUDIO" },
        diff: { camera: { enabled: true, act: true }, tape: { enabled: false }, audio: { enabled: false } },
      },
      {
        name: "80 年代のニュース取材 (サチコン)",
        note: "肩乗せの取材用カメラ。素直な階調で、わずかに残像が付く",
        osd: { ja: "80s ﾆｭｰｽ", en: "80S NEWS" },
        diff: {
          camera: { enabled: true, target_gamma: 1.0, camera_gamma: 0.43, capacitive_lag: 0.05, photo_lag: 0.03, burn_rate: 0.04 },
          tape: { enabled: false },
          audio: { enabled: false },
        },
      },
      {
        name: "80 年代のベータカム取材",
        note: "撮像管カメラと酸化鉄テープの一体型。色がにじまず、家庭用よりはっきり映る。わずかなざらつきが残る",
        osd: { ja: "80s BETACAM", en: "80S BETACAM" },
        diff: {
          camera: { enabled: true, target_gamma: 1.0, camera_gamma: 0.43, capacitive_lag: 0.05, photo_lag: 0.03, burn_rate: 0.04 },
          tape: { format: "betacam" },
          audio: { mode: "linear" },
        },
      },
      {
        name: "90 年代のベータカム SP",
        note: "メタルテープの放送用デッキ。細部と色の輪郭がほぼそのまま残る",
        osd: { ja: "90s BCAM SP", en: "90S BCAM SP" },
        diff: { tape: { format: "betacam_sp" }, audio: { mode: "hifi" } },
      },
      {
        name: "70 年代の U マチック取材",
        note: "撮像管カメラと 3/4 インチのポータブルデッキ。家庭用より雑音が少ないが、色の輪郭は低域変換らしくにじむ",
        osd: { ja: "70s U-MATIC", en: "70S U-MATIC" },
        diff: {
          camera: { enabled: true, target_gamma: 1.0, camera_gamma: 0.43, capacitive_lag: 0.08, photo_lag: 0.05, burn_rate: 0.05 },
          tape: { format: "umatic" },
          audio: { mode: "linear" },
        },
      },
      {
        name: "80 年代の 1 インチ完パケ",
        note: "放送局の編集室のマスターテープ。画質はほぼ放送のままで、コンポジット特有のドットの動きが残る",
        osd: { ja: "80s 1 INCH", en: "80S 1 INCH" },
        diff: { tape: { format: "type_c" }, audio: { mode: "linear" } },
      },
      {
        name: "使い古した撮像管カメラ",
        note: "色ずれ、焼き付き、しみが出た寿命間近のカメラ",
        osd: { ja: "ﾚｯｶ ｻﾂｿﾞｳｶﾝ", en: "WORN TUBES" },
        diff: {
          camera: {
            enabled: true, target_gamma: 0.7, camera_gamma: 0.65, aging: 0.75, blemishes: 25, hysteresis: 0.03, burn_rate: 0.2,
            burn_recovery: 0.02, mismatch: 0.6, registration_px: 2.5, amp_drive: 1.2, amp_asymmetry: 0.6,
          },
          tape: { enabled: false },
          audio: { enabled: false },
        },
      },
      {
        name: "撮像管の効果だけ",
        note: "テープも放送信号も通さず、カメラの残像・色ずれ・焼き付きだけを掛ける",
        osd: { ja: "ｻﾂｿﾞｳｶﾝ ﾉﾐ", en: "TUBE ONLY" },
        diff: { camera: { enabled: true }, encoder: { enabled: false }, tape: { enabled: false }, audio: { enabled: false } },
      },
    ],
  },
  {
    name: "VHS・ベータのビデオデッキ",
    osd: { ja: "VHS･ﾍﾞｰﾀ", en: "VHS / BETA" },
    presets: [
      {
        name: "VHS 標準 (SP)",
        note: "状態の良いテープの標準録画。すべての設定の初期値",
        osd: { ja: "VHS ﾋｮｳｼﾞｭﾝ", en: "VHS SP" },
        diff: {},
      },
      {
        name: "VHS 3 倍 (EP)",
        note: "長時間録画。輪郭がぼけ、色ノイズが増え、音もこもる",
        osd: { ja: "VHS 3ﾊﾞｲ", en: "VHS EP" },
        diff: {
          tape: { luma_bw_mhz: 2.2, chroma_bw_khz: 350, chroma_phase_noise_deg: 6, dropout_rate: 0.00125, dropout_length: 160 },
          transport: { jitter_samples: 0.8, head_switch_offset: 16 },
          audio: { tape_speed: 0.333, hiss_db: -46, wow_pct: 0.2, flutter_pct: 0.12 },
          deck: { tape_speed: "ep" },
        },
      },
      {
        name: "何度も再生したレンタルビデオ",
        note: "すり切れた市販テープ。画面下の乱れとドロップアウトが目立つ",
        osd: { ja: "ﾚﾝﾀﾙ ﾋﾞﾃﾞｵ", en: "RENTAL TAPE" },
        diff: {
          tape: { luma_bw_mhz: 2.6, luma_noise_ire: 3.5, chroma_noise_ire: 2, chroma_phase_noise_deg: 5, dropout_rate: 0.0017, dropout_length: 500, crease_rate: 1 },
          transport: { jitter_samples: 0.8, head_switch_lines: 7, head_switch_offset: 14, skew_samples: 4, tracking_error: 0.1 },
          audio: { mode: "hifi", hifi_buzz: 0.25, dropout_rate: 0.2 },
        },
      },
      {
        name: "ダビングを重ねた VHS",
        note: "3 回ダビングした孫コピー。輪郭が太り、色がにじむ",
        osd: { ja: "ﾀﾞﾋﾞﾝｸﾞ VHS", en: "VHS DUBBED" },
        diff: { audio: { hiss_db: -44, high_cut_hz: 7000, wow_pct: 0.25 }, dubs: 3 },
      },
      {
        name: "劣化した VHS テープ",
        note: "長く放置したテープ。色が褪せ、ノイズバーと画面の揺れが出る",
        osd: { ja: "ﾚｯｶ VHS", en: "VHS WORN" },
        diff: {
          tape: { luma_bw_mhz: 2.0, luma_noise_ire: 6, chroma_bw_khz: 300, chroma_noise_ire: 4, chroma_phase_noise_deg: 10, saturation_ire: 25, dropout_rate: 0.0045, dropout_length: 500, crease_rate: 2, head_clog_rate: 0.5 },
          transport: { jitter_samples: 1.5, wow_samples: 2, head_switch_lines: 8, head_switch_offset: 20, tracking_error: 0.35, vertical_jitter: 0.6 },
          audio: { high_cut_hz: 7000, hiss_db: -44, wow_pct: 0.35, flutter_pct: 0.2, dropout_rate: 0.4, drive_db: 4 },
        },
      },
      {
        name: "劣化テープで暴れる TBC",
        note: "時間軸補正が同期を見失い、ラインの束が横に飛ぶ",
        osd: { ja: "TBC ｴﾗｰ", en: "TBC ERROR" },
        diff: {
          tape: { luma_noise_ire: 5, dropout_rate: 0.0033, dropout_length: 500 },
          transport: { jitter_samples: 2.5, head_switch_offset: 24, tracking_error: 0.45, skew_samples: 12 },
          tbc: { enabled: true, window_samples: 20, gate_samples: 4, reacquire_lines: 6, error_rate: 0.004 },
        },
      },
      {
        // 実機の VHS で同じ映像を重ねてダビングした映像 (2〜10 世代) の帯域ごとの伸びに合わせた値
        name: "輪郭強調の強い VHS デッキ",
        note: "再生時に輪郭を持ち上げるデッキ。縁に白い線が付く",
        osd: { ja: "ﾘﾝｶｸ ｷｮｳﾁｮｳ", en: "VHS SHARP" },
        diff: {
          tape: {
            luma_eq: {
              enabled: true,
              bands: [
                { kind: "peaking", freq_mhz: 0.5, gain_db: 0, q: 1 },
                { kind: "peaking", freq_mhz: 1.5, gain_db: 4, q: 0.7 },
                { kind: "peaking", freq_mhz: 2, gain_db: 0, q: 1 },
                { kind: "peaking", freq_mhz: 3, gain_db: 0, q: 1 },
              ],
            },
          },
        },
      },
      {
        name: "S-VHS 高画質デッキ (TBC 付き)",
        note: "マニア向けの上位機。細部が残り、画面の揺れもない。音声は Hi-Fi",
        osd: { ja: "S-VHS + TBC", en: "S-VHS + TBC" },
        diff: {
          tape: { format: "svhs" },
          transport: { head_switch_lines: 2, head_switch_offset: -36 },
          tbc: { enabled: true, reacquire_lines: 1 },
          audio: { mode: "hifi" },
        },
      },
      {
        name: "ベータ",
        note: "80 年代のベータマックス。VHS よりわずかに細かい",
        osd: { ja: "ﾍﾞｰﾀ", en: "BETA" },
        diff: { tape: { format: "beta" } },
      },
      {
        name: "ヨーロッパの PAL VHS",
        note: "625 ライン 50 Hz の VHS。簡易型の PAL 受像機で見るので色の縞が出る",
        osd: { ja: "PAL VHS", en: "PAL VHS" },
        diff: { ...standardDiffs.pal, decoder: { pal_delay_line: false, burst_pll: 0.3 } },
      },
    ],
  },
  {
    name: "テレビ放送",
    osd: { ja: "ﾃﾚﾋﾞ ﾎｳｿｳ", en: "TV BROADCAST" },
    presets: [
      {
        name: "きれいに映るアナログ放送",
        note: "テープを通さない受信映像。ドットクロールとクロスカラーだけが出る",
        osd: { ja: "ｱﾅﾛｸﾞ ﾎｳｿｳ", en: "ANALOG TV" },
        diff: { tape: { enabled: false }, audio: { enabled: false } },
      },
      {
        name: "室内アンテナで見るテレビ",
        note: "砂嵐まじりの画面に、ゴーストと電波の干渉縞が重なる",
        osd: { ja: "ｼﾂﾅｲ ｱﾝﾃﾅ", en: "RABBIT EARS" },
        diff: {
          tape: { enabled: false },
          rf: { enabled: true, placement: "after_tape", snow_ire: 7, ghost_gain: 0.22, ghost_delay_us: 2, interference_ire: 1.5, sound_beat: 0.4 },
          audio: { enabled: false },
        },
      },
      {
        name: "電波の弱い放送を録画した VHS",
        note: "スノーとゴーストごとテープに記録した遠距離受信の録画",
        osd: { ja: "ｼﾞｬｸﾃﾞﾝｶｲ", en: "WEAK SIGNAL" },
        diff: {
          rf: { enabled: true, placement: "before_tape", snow_ire: 8, ghost_gain: 0.25, ghost_delay_us: 2.5 },
        },
      },
      {
        name: "飛行機で揺れる放送の録画",
        note: "上空を飛行機が通り、明るさがゆっくり波打つ",
        osd: { ja: "ﾌﾗｯﾀｰ", en: "AIR FLUTTER" },
        diff: {
          rf: {
            enabled: true, placement: "before_tape", snow_ire: 2, ghost_gain: 0.1,
            agc_enabled: true, agc_mode: "keyed", agc_time_ms: 150, signal_db: -14, flutter_db: 9, flutter_hz: 4,
          },
        },
      },
      {
        name: "字幕付き放送 (EIA-608)",
        note: "アメリカのクローズドキャプション。文面は「VBI」の設定で変える",
        osd: { ja: "ｼﾞﾏｸ ﾎｳｿｳ", en: "CC BROADCAST" },
        diff: {
          tape: { enabled: false },
          vbi: { enabled: true, closed_caption: true },
          decoder: { caption_display: true, caption_channel: 1 },
          audio: { enabled: false },
        },
      },
      {
        name: "文字放送 (JTES)",
        note: "日本の文字多重放送の番組画面を受信機で表示する",
        osd: { ja: "ﾓｼﾞ ﾎｳｿｳ", en: "TELETEXT" },
        diff: {
          tape: { enabled: false },
          vbi: { enabled: true, teletext: true, teletext_system: "jtes", vitc: false },
          decoder: { teletext_display: true, teletext_program: 100, teletext_page: 1 },
          audio: { enabled: false },
        },
      },
    ],
  },
  {
    name: "ゲーム機・パソコン",
    osd: { ja: "ｹﾞｰﾑ･ﾊﾟｿｺﾝ", en: "GAMES / PC" },
    presets: [
      {
        name: "80 年代のゲーム機 (RF 接続)",
        note: "アンテナ端子につないだ画面。色がにじみ、薄い縞とざらつきが乗る",
        osd: { ja: "ｹﾞｰﾑ RF", en: "GAME RF" },
        diff: {
          tape: { enabled: false },
          rf: { enabled: true, placement: "after_tape", snow_ire: 2.5, ghost_gain: 0.05, ghost_delay_us: 0.6, interference_ire: 1.5, sound_beat: 0.4 },
          audio: { enabled: false },
        },
      },
      {
        name: "90 年代のゲーム機 (ビデオ端子)",
        note: "黄色い端子の接続。ドットの境目に虹色のにじみが出る",
        osd: { ja: "ｹﾞｰﾑ ﾋﾞﾃﾞｵ", en: "GAME VIDEO" },
        diff: { tape: { enabled: false }, encoder: { luma_bw_mhz: 5 }, audio: { enabled: false } },
      },
      {
        name: "CGA・Apple II のコンポジット出力",
        note: "白黒の細かい縞が色に化ける。画像入力を「ドットクロック同期」にすると正確に出る",
        osd: { ja: "CGA/Apple II", en: "CGA/APPLE II" },
        diff: { ntsc_228: true, tape: { enabled: false }, encoder: { luma_bw_mhz: 6 }, decoder: { yc_separation: "notch" }, audio: { enabled: false } },
      },
    ],
  },
  {
    name: "取り込み・ネット動画",
    osd: { ja: "ﾈｯﾄ ﾄﾞｳｶﾞ", en: "WEB / CAPTURE" },
    presets: [
      {
        name: "VHS を DVD レコーダーで保存",
        note: "テープの映像に、動きの速い場面のブロックノイズが加わる",
        osd: { ja: "DVD ﾀﾞﾋﾞﾝｸﾞ", en: "VHS TO DVD" },
        diff: {
          capture: { enabled: true, bitrate_kbps: 4500, chroma_subsampling: "420", gop: 15 },
          audio: { codec_kbps: 192 },
        },
      },
      {
        name: "2000 年代のパソコン取り込み",
        note: "USB キャプチャで取り込んだ VHS。黒が浮き、ときどきコマ落ちする",
        osd: { ja: "PC ﾄﾘｺﾐ", en: "PC CAPTURE" },
        diff: {
          transport: { vertical_jitter: 0.3 },
          capture: { enabled: true, levels: "washed_out", bitrate_kbps: 1200, gop: 30, frame_drop_rate: 0.01 },
          audio: { agc: 0.6, hum_db: -58, sample_rate_hz: 32000, codec_kbps: 96 },
        },
      },
      {
        name: "安価な USB キャプチャ (Motion JPEG)",
        note: "1 枚ずつ JPEG で取り込む機器。平らな所がタイル状になる",
        osd: { ja: "USB M-JPEG", en: "USB M-JPEG" },
        diff: {
          capture: { enabled: true, codec_type: "mjpeg", chroma_subsampling: "422", bitrate_kbps: 6000, frame_drop_rate: 0.005 },
          audio: { hum_db: -62, codec_kbps: 128 },
        },
      },
      {
        name: "動画サイトに上げた VHS (VP9)",
        note: "テープのノイズが圧縮で塗りつぶされ、のっぺりした画になる",
        osd: { ja: "ﾈｯﾄ VP9", en: "WEB VP9" },
        diff: {
          capture: { enabled: true, codec_type: "vp9", chroma_subsampling: "420", bitrate_kbps: 600, gop: 150, motion_search: 16 },
          audio: { codec_kbps: 128 },
        },
      },
      {
        name: "転載を重ねたネット動画",
        note: "初期の動画サイト風。ブロックノイズだらけで音もこもる",
        osd: { ja: "ﾃﾝｻｲ ﾄﾞｳｶﾞ", en: "WEB REUPLOAD" },
        diff: {
          capture: { enabled: true, chroma_subsampling: "420", bitrate_kbps: 450, gop: 60, rate_control: 0.8, frame_drop_rate: 0.03 },
          audio: { agc: 0.8, sample_rate_hz: 22000, mono: true, codec_kbps: 32 },
        },
      },
    ],
  },
  {
    name: "DV テープ",
    osd: { ja: "DV ﾃｰﾌﾟ", en: "DV TAPE" },
    presets: [
      {
        name: "DV をデジタルのまま取り込み",
        note: "FireWire 接続。DV 圧縮の劣化だけが付く",
        osd: { ja: "DV FireWire", en: "DV FIREWIRE" },
        diff: { tape: { format: "dv" }, encoder: { enabled: false }, audio: { enabled: false } },
      },
      {
        name: "DV を S 映像でテレビに出力",
        note: "DV カメラやデッキをテレビにつないで見た画",
        osd: { ja: "DV S ｴｲｿﾞｳ", en: "DV S-VIDEO" },
        diff: { tape: { format: "dv" }, output: { connection: "s_video" }, audio: { enabled: false } },
      },
      {
        name: "傷んだ DV テープ",
        note: "モザイク状のブロックノイズが走り、音も途切れる",
        osd: { ja: "ﾚｯｶ DV", en: "DV WORN" },
        diff: {
          tape: { format: "dv" },
          encoder: { enabled: false },
          dv: wornDv,
          audio: { enabled: true, mode: "digital", digital_error_rate: 0.8, digital_burst_ms: 70, digital_frame_ms: 33 },
        },
      },
      {
        name: "壊れた DV ファイル",
        note: "誤り訂正も補間もなし。化けたブロックがそのまま見える",
        osd: { ja: "DV ﾃﾞｰﾀ ﾊｿﾝ", en: "DV CORRUPT" },
        diff: {
          tape: { format: "dv" },
          encoder: { enabled: false },
          dv: { noise_rate: 4, noise_length: 60, noise_density: 0.03, ecc: false, concealment: false },
          audio: { enabled: false },
        },
      },
    ],
  },
  {
    name: "DVD・Video CD・LaserDisc・CED",
    osd: { ja: "ﾋﾞﾃﾞｵ ﾃﾞｨｽｸ", en: "VIDEO DISC" },
    presets: [
      {
        name: "DVD (4:3)",
        note: "テレビ番組などの標準的な DVD をコンポーネント接続で再生",
        osd: { ja: "DVD 4:3", en: "DVD 4:3" },
        diff: { dvd: { enabled: true, output: "component", bitrate_kbps: 6000 } },
      },
      {
        name: "DVD (16:9 ワイド)",
        note: "映画などのワイド収録 (アナモルフィック) の DVD",
        osd: { ja: "DVD 16:9", en: "DVD 16:9" },
        diff: { dvd: { enabled: true, aspect: "sixteen_nine", output: "component" }, ...wide },
      },
      {
        name: "傷だらけの DVD",
        note: "読み取れずに画面がブロック状に崩れ、音も飛ぶ",
        osd: { ja: "DVD ｷｽﾞ", en: "DVD SCRATCH" },
        diff: {
          dvd: {
            enabled: true, output: "component", read_error_rate: 3, scratch_rate: 1.5,
            scratch_length: 300, scratch_density: 0.5, ecc: false, concealment: true,
          },
          audio: { enabled: true, mode: "digital", digital_error_rate: 0.6, digital_burst_ms: 120, digital_frame_ms: 32 },
        },
      },
      {
        name: "Video CD",
        note: "CD に収めた低解像度の MPEG-1。全体がぼやけ、動くと崩れる",
        osd: { ja: "Video CD", en: "VIDEO CD" },
        diff: { vcd: { enabled: true } },
      },
      {
        name: "傷だらけの Video CD",
        note: "誤り訂正が追いつかず、横長のブロックが崩れる",
        osd: { ja: "VCD ｷｽﾞ", en: "VCD SCRATCH" },
        diff: {
          vcd: { enabled: true, disc: { scratch_rate: 1, scratch_length: 500, scratch_density: 0.6, error_correction: false } },
        },
      },
      {
        name: "LaserDisc",
        note: "アナログ記録の光ディスク。VHS より細かく、わずかに粒状のノイズがある",
        osd: { ja: "LaserDisc", en: "LASERDISC" },
        diff: { ld: { enabled: true, disc: { disc_type: "cav" }, channel: { cnr_db: 46 } } },
      },
      {
        name: "腐食した LaserDisc",
        note: "反射膜の腐食 (Disc Rot) で、白黒の点と筋が画面を覆う",
        osd: { ja: "LD ﾌｼｮｸ", en: "LD ROT" },
        diff: {
          ld: {
            enabled: true,
            disc: { disc_type: "clv" },
            channel: { cnr_db: 34, doc: false },
            defects: {
              pinholes: 400, dust: 800, dust_size_um: 200, scratches: 12, scratch_length_mm: 25,
              scratch_width_um: 40, rot_areas: 3, rot_size_mm: 12, rot_severity: 0.8,
            },
          },
        },
      },
      {
        name: "CED (SelectaVision)",
        note: "レコードのように針で溝をなぞるビデオディスク。ときどき短い横筋が出る",
        osd: { ja: "CED", en: "CED" },
        diff: { ced: { enabled: true, disc: { start_minutes: 10 } } },
      },
      {
        name: "ゴミの多い CED",
        note: "針がゴミで跳ねて横筋が続き、溝を飛んで場面が戻る",
        osd: { ja: "CED ﾖｺﾞﾚ", en: "CED DUSTY" },
        diff: {
          ced: {
            enabled: true,
            disc: { start_minutes: 45, eccentricity_um: 150, warp_mm: 0.8 },
            stylus: { wear: 0.2 },
            channel: { cnr_db: 42 },
            defects: { dust: 30000, dust_size_um: 9, scratches: 20 },
          },
        },
      },
    ],
  },
  {
    name: "アナログハイビジョン",
    osd: { ja: "ﾊｲﾋﾞｼﾞｮﾝ", en: "ANALOG HD" },
    presets: [
      {
        name: "ハイビジョン放送 (MUSE)",
        note: "90 年代の衛星ハイビジョン放送。動く部分だけ解像度が落ちる",
        osd: { ja: "MUSE", en: "MUSE" },
        diff: { muse: { enabled: true, channel_filter: true, channel_mhz: 8.1 }, ...wide },
      },
      {
        name: "受信状態の悪い MUSE",
        note: "雨の日の衛星受信と簡易デコーダ。全体がぼけてざらつく",
        osd: { ja: "MUSE ﾚｯｶ", en: "MUSE WEAK" },
        diff: {
          muse: { enabled: true, decoder_mode: "intra_field", noise: 3.5, gain_error_pct: 8, channel_filter: true, channel_mhz: 5.5 },
          ...wide,
        },
      },
      {
        name: "ハイビジョン録画 (W-VHS)",
        note: "家庭用ハイビジョンデッキの録画",
        osd: { ja: "W-VHS", en: "W-VHS" },
        diff: { wvhs: { enabled: true }, ...wide },
      },
      {
        name: "劣化した W-VHS テープ",
        note: "上下のライン間で明るさがずれ、細い筋状の抜けが出る",
        osd: { ja: "W-VHS ﾚｯｶ", en: "W-VHS WORN" },
        diff: {
          wvhs: {
            enabled: true, noise: 0.08, channel_mhz: 12, gain_mismatch_pct: 6, offset_mismatch: 2,
            wow_ns: 800, jitter_ns: 5, head_jitter_ns: 15, skew_ns: 200,
            dropouts_per_field: 4, dropout_us: 20, clog_rate: 0.01, clog_fields: 30,
          },
          ...wide,
        },
      },
    ],
  },
];

/**
 * NTSC / PAL・テープの経路で動くプリセットだけのカテゴリ (空になったカテゴリは除く)。
 * MUSE / W-VHS / DVD / LD / CED / VCD の経路を扱わない画面 (かんたんモード・モバイル) 用。
 */
export const tapePathCategories: PresetCategory[] = presetCategories
  .map((c) => ({
    ...c,
    presets: c.presets.filter(({ diff: d }) => !d.muse && !d.wvhs && !d.dvd && !d.ld && !d.ced && !d.vcd),
  }))
  .filter((c) => c.presets.length > 0);
