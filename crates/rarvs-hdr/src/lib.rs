//! HDR 映像 (PQ / HLG・BT.2020 / Display P3) をシーンリニアな f32 (`LinearFrame`) に変換する。
//!
//! ffmpeg には色空間の変換もトーンマップもさせず、YUV→RGB だけ (16 bit フルレンジの `rgb48le`) を
//! 頼む。そこから先は、元の信号の伝達関数 (EOTF) と原色をここで外して Rec.709 のリニア光にする:
//!
//! ```text
//! rgb48le (PQ / HLG 符号) ─ EOTF ─▶ 表示輝度 [nit] ─ ÷ 基準白 ─▶ 原色変換 (→ Rec.709) ─▶ LinearFrame
//! ```
//!
//! `LinearFrame` では 1.0 が撮像管カメラの白にあたる。基準白 ([`HdrConfig::paper_white_nits`]、既定
//! 203 nit = ITU-R BT.2408 の SDR 基準白) を 1.0 に置き、それを超える光は 1.0 より大きい値として残す。
//! トーンマップで潰さないので、ハイライトはカメラのコメットテールやブルーミングとして効く。

use rarvs_core::video::LinearFrame;
use rayon::prelude::*;

/// 伝達関数
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transfer {
    /// SMPTE ST 2084 (HDR10 / Dolby Vision profile 8.1 の基本層)。符号 1.0 = 10000 nit
    Pq,
    /// ARIB STD-B67 (HLG)
    Hlg,
}

/// 原色
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Primaries {
    Bt2020,
    /// Display P3 (D65 白色点)
    P3D65,
}

/// 入力が HDR だと判った映像の形式
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HdrFormat {
    pub transfer: Transfer,
    pub primaries: Primaries,
}

impl HdrFormat {
    /// ffprobe の `color_transfer` / `color_primaries` から判定する。HDR でなければ `None`
    /// (`primaries` が不明なら HDR の標準である BT.2020 とみなす)。
    pub fn from_tags(color_transfer: &str, color_primaries: &str) -> Option<Self> {
        let transfer = match color_transfer.trim() {
            "smpte2084" => Transfer::Pq,
            "arib-std-b67" => Transfer::Hlg,
            _ => return None,
        };
        let primaries = match color_primaries.trim() {
            "smpte432" => Primaries::P3D65,
            _ => Primaries::Bt2020,
        };
        Some(Self {
            transfer,
            primaries,
        })
    }

    /// 画面の色 (ガンマ 2.2、1.0 = 基準白) を、この形式の符号 (0..1) にする。[`HdrConverter::pixel`] の逆
    pub fn encode_rgb(self, rgb: [f64; 3], cfg: &HdrConfig) -> [f64; 3] {
        let light = rgb.map(|v| v.max(0.0).powf(2.2) * cfg.paper_white_nits.max(1.0) as f64);
        let nits = from_bt709(self.primaries).map(|m| m[0] * light[0] + m[1] * light[1] + m[2] * light[2]);
        match self.transfer {
            Transfer::Pq => nits.map(pq_inverse_eotf),
            Transfer::Hlg => {
                // 逆 OOTF: 表示光 = Lw · Ys^(γ-1) · E なので、輝度から Ys を求めて割る
                let lw = cfg.hlg_peak_nits.max(1.0) as f64;
                let gamma = 1.2 + 0.42 * (lw / 1000.0).log10();
                let k = luma_coeffs(self.primaries);
                let y = (0..3).map(|i| k[i] as f64 * nits[i]).sum::<f64>() / lw;
                if y <= 0.0 {
                    return [0.0; 3];
                }
                let gain = lw * y.powf((gamma - 1.0) / gamma);
                nits.map(|v| hlg_oetf(v / gain))
            }
        }
    }

    /// ffmpeg に頼む出力の画素形式。変換はこのクレートが行う
    pub const FFMPEG_PIX_FMT: &'static str = "rgb48le";
}

/// 変換の設定
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HdrConfig {
    /// `LinearFrame` の 1.0 にあたる輝度 [nit]
    pub paper_white_nits: f32,
    /// HLG のシステムガンマの基準にする表示のピーク輝度 [nit] (BT.2100 は 1000)
    pub hlg_peak_nits: f32,
    /// 出力の上限 (基準白の何倍まで通すか)。極端な高輝度を打ち切る
    pub max_headroom: f32,
}

impl Default for HdrConfig {
    fn default() -> Self {
        Self {
            paper_white_nits: 203.0,
            hlg_peak_nits: 1000.0,
            max_headroom: 50.0,
        }
    }
}

// ---- 伝達関数 ----

const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// PQ の EOTF。符号 (0..1) → 表示輝度 [nit] (0..10000)
pub fn pq_eotf(e: f64) -> f64 {
    let p = e.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    let num = (p - PQ_C1).max(0.0);
    let den = PQ_C2 - PQ_C3 * p;
    10000.0 * (num / den).powf(1.0 / PQ_M1)
}

/// PQ の逆 EOTF (テスト・往復用)。表示輝度 [nit] → 符号
pub fn pq_inverse_eotf(nits: f64) -> f64 {
    let y = (nits / 10000.0).clamp(0.0, 1.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 0.284_668_92;
const HLG_C: f64 = 0.559_910_73;

/// HLG の逆 OETF。符号 (0..1) → シーンリニア (0..1)
pub fn hlg_inverse_oetf(e: f64) -> f64 {
    let e = e.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// HLG の OETF (テスト・往復用)。シーンリニア → 符号
pub fn hlg_oetf(l: f64) -> f64 {
    let l = l.clamp(0.0, 1.0);
    if l <= 1.0 / 12.0 {
        (3.0 * l).sqrt()
    } else {
        HLG_A * (12.0 * l - HLG_B).ln() + HLG_C
    }
}

/// 原色を Rec.709 にする 3×3 (リニア光、D65)
fn to_bt709(p: Primaries) -> [[f32; 3]; 3] {
    match p {
        Primaries::Bt2020 => [
            [1.660_491, -0.587_641, -0.072_850],
            [-0.124_550, 1.132_900, -0.008_349],
            [-0.018_151, -0.100_579, 1.118_730],
        ],
        Primaries::P3D65 => [
            [1.224_940, -0.224_940, 0.0],
            [-0.042_057, 1.042_057, 0.0],
            [-0.019_638, -0.078_636, 1.098_274],
        ],
    }
}

/// [`to_bt709`] の逆 (Rec.709 → その原色)
fn from_bt709(p: Primaries) -> [[f64; 3]; 3] {
    match p {
        Primaries::Bt2020 => [
            [0.627_404, 0.329_283, 0.043_313],
            [0.069_097, 0.919_540, 0.011_362],
            [0.016_391, 0.088_013, 0.895_595],
        ],
        Primaries::P3D65 => [
            [0.822_462, 0.177_538, 0.0],
            [0.033_194, 0.966_806, 0.0],
            [0.017_083, 0.072_397, 0.910_520],
        ],
    }
}

/// 原色の輝度係数 (HLG の OOTF が使う)
fn luma_coeffs(p: Primaries) -> [f32; 3] {
    match p {
        Primaries::Bt2020 => [0.2627, 0.6780, 0.0593],
        Primaries::P3D65 => [0.2290, 0.6917, 0.0793],
    }
}

/// HDR 映像を `LinearFrame` に変換する器。符号→リニアの表を持つので、使い回す
pub struct HdrConverter {
    format: HdrFormat,
    cfg: HdrConfig,
    /// 16 bit 符号 → (PQ: 基準白を 1 とする光量 / HLG: シーンリニア 0..1)
    lut: Vec<f32>,
    matrix: [[f32; 3]; 3],
    luma: [f32; 3],
}

impl HdrConverter {
    pub fn new(format: HdrFormat, cfg: HdrConfig) -> Self {
        let pw = cfg.paper_white_nits.max(1.0) as f64;
        let lut = (0..=u16::MAX)
            .into_par_iter()
            .map(|i| {
                let e = i as f64 / 65535.0;
                match format.transfer {
                    Transfer::Pq => (pq_eotf(e) / pw) as f32,
                    Transfer::Hlg => hlg_inverse_oetf(e) as f32,
                }
            })
            .collect();
        Self {
            format,
            cfg,
            lut,
            matrix: to_bt709(format.primaries),
            luma: luma_coeffs(format.primaries),
        }
    }

    pub fn format(&self) -> HdrFormat {
        self.format
    }

    /// 1 画素 (16 bit の R, G, B 符号) を Rec.709 のリニア光 (基準白 = 1.0) にする
    #[inline]
    pub fn pixel(&self, rgb: [u16; 3]) -> [f32; 3] {
        let c = [
            self.lut[rgb[0] as usize],
            self.lut[rgb[1] as usize],
            self.lut[rgb[2] as usize],
        ];
        let c = match self.format.transfer {
            Transfer::Pq => c,
            Transfer::Hlg => {
                // OOTF: 表示光 = Lw · Ys^(γ-1) · E (γ はピーク輝度で決まるシステムガンマ)
                let lw = self.cfg.hlg_peak_nits.max(1.0);
                let gamma = 1.2 + 0.42 * (lw / 1000.0).log10();
                let ys = self.luma[0] * c[0] + self.luma[1] * c[1] + self.luma[2] * c[2];
                let k = lw / self.cfg.paper_white_nits.max(1.0) * ys.max(0.0).powf(gamma - 1.0);
                [c[0] * k, c[1] * k, c[2] * k]
            }
        };
        let m = &self.matrix;
        let top = self.cfg.max_headroom.max(1.0);
        std::array::from_fn(|i| {
            (m[i][0] * c[0] + m[i][1] * c[1] + m[i][2] * c[2]).clamp(0.0, top)
        })
    }

    /// `rgb48le` (リトルエンディアン 16 bit の R, G, B, ...) のバイト列を変換する。
    /// `bytes` の長さが `width * height * 6` でなければ `None`
    pub fn convert_rgb48le(&self, width: usize, height: usize, bytes: &[u8]) -> Option<LinearFrame> {
        if bytes.len() != width * height * 6 {
            return None;
        }
        let mut data = vec![0f32; width * height * 3];
        data.par_chunks_mut(width.max(1) * 3)
            .zip(bytes.par_chunks(width.max(1) * 6))
            .for_each(|(out, src)| {
                for (o, s) in out.chunks_exact_mut(3).zip(src.chunks_exact(6)) {
                    let v = |i: usize| u16::from_le_bytes([s[i], s[i + 1]]);
                    o.copy_from_slice(&self.pixel([v(0), v(2), v(4)]));
                }
            });
        LinearFrame::from_raw(width, height, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pq_reference_points() {
        assert!(pq_eotf(0.0).abs() < 1e-6);
        assert!((pq_eotf(1.0) - 10000.0).abs() < 1.0);
        // 203 nit (基準白) の符号は約 0.58
        let e = pq_inverse_eotf(203.0);
        assert!((e - 0.58).abs() < 0.01, "{e}");
        assert!((pq_eotf(e) - 203.0).abs() < 0.01);
    }

    #[test]
    fn hlg_round_trip_and_ref_white() {
        for l in [0.0, 0.01, 1.0 / 12.0, 0.3, 1.0] {
            assert!((hlg_inverse_oetf(hlg_oetf(l)) - l).abs() < 1e-9, "{l}");
        }
        // 符号 0.75 (基準白) → 1000 nit のシステムガンマで約 203 nit
        let e = hlg_inverse_oetf(0.75);
        let y = e.powf(1.2);
        assert!((1000.0 * y - 203.0).abs() < 3.0, "{}", 1000.0 * y);
    }

    #[test]
    fn tags() {
        let f = HdrFormat::from_tags("smpte2084", "bt2020").unwrap();
        assert_eq!((f.transfer, f.primaries), (Transfer::Pq, Primaries::Bt2020));
        assert_eq!(
            HdrFormat::from_tags("arib-std-b67", "smpte432").unwrap().primaries,
            Primaries::P3D65
        );
        assert!(HdrFormat::from_tags("bt709", "bt709").is_none());
    }

    /// 画面の色を符号にして変換器に通すと、元の色のリニア光に戻る
    #[test]
    fn encoded_colors_come_back() {
        let cfg = HdrConfig::default();
        for transfer in [Transfer::Pq, Transfer::Hlg] {
            for primaries in [Primaries::Bt2020, Primaries::P3D65] {
                let f = HdrFormat { transfer, primaries };
                let c = HdrConverter::new(f, cfg);
                for rgb in [[0, 0, 0], [255, 255, 255], [255, 0, 0], [51, 102, 153]] {
                    let code = f.encode_rgb(rgb.map(|v| v as f64 / 255.0), &cfg).map(|v| (v * 65535.0).round() as u16);
                    let back = c.pixel(code);
                    for i in 0..3 {
                        let want = (rgb[i] as f32 / 255.0).powf(2.2);
                        assert!((back[i] - want).abs() < 0.01, "{f:?} {rgb:?} {back:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn matrices_keep_white() {
        for p in [Primaries::Bt2020, Primaries::P3D65] {
            for row in to_bt709(p) {
                assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-3, "{p:?}");
            }
        }
    }

    #[test]
    fn pq_paper_white_maps_to_one() {
        let c = HdrConverter::new(
            HdrFormat { transfer: Transfer::Pq, primaries: Primaries::Bt2020 },
            HdrConfig::default(),
        );
        let e = (pq_inverse_eotf(203.0) * 65535.0).round() as u16;
        let p = c.pixel([e, e, e]);
        for v in p {
            assert!((v - 1.0).abs() < 0.01, "{p:?}");
        }
        // 1000 nit は基準白の約 4.9 倍 (トーンマップで潰さない)
        let e = (pq_inverse_eotf(1000.0) * 65535.0).round() as u16;
        assert!((c.pixel([e, e, e])[1] - 1000.0 / 203.0).abs() < 0.05);
    }

    #[test]
    fn rgb48_frame_converts() {
        let c = HdrConverter::new(
            HdrFormat { transfer: Transfer::Hlg, primaries: Primaries::Bt2020 },
            HdrConfig::default(),
        );
        let mut bytes = Vec::new();
        for _ in 0..4 {
            for v in [0u16, 49151, 65535] {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let f = c.convert_rgb48le(2, 2, &bytes).unwrap();
        assert_eq!((f.width, f.height), (2, 2));
        assert!(f.data.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(c.convert_rgb48le(2, 2, &bytes[1..]).is_none());
    }
}
