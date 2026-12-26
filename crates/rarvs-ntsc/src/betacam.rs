//! ベータカム ([`rarvs_betacam`]) をパイプラインにつなぐ: 共通のテープ設定の変換、ダビングの世代、
//! デッキの出力端子に渡す信号の帯域。

use crate::params::{EncoderParams, Params};
use crate::tape::{Doc, TapeScan, defect_config, doc_config, rf_transfer};
use crate::timing::Standard;
use rarvs_betacam::{BetacamSim, TapeConfig};
use rarvs_composite::frame::{VideoFrame, YiqFrame};

/// デッキの出力回路の帯域 [MHz]。テープの帯域 (Y 5.5 / 色差 2.0) を狭めないだけの広さ
const OUT_LUMA_MHZ: f32 = 6.0;
const OUT_CHROMA_MHZ: f32 = 4.0;
/// コンポーネント出力で色差を取り出すローパス [MHz]
pub const COMPONENT_CHROMA_MHZ: f32 = 3.0;

fn tape_config(p: &Params, s: &Standard) -> TapeConfig {
    let (t, tr) = (&p.tape, &p.transport);
    TapeConfig {
        y_fm_hz: [t.fm_sync_mhz * 1e6, t.fm_white_mhz.max(t.fm_sync_mhz + 0.1) * 1e6],
        y_bw_hz: t.luma_bw_mhz * 1e6,
        c_bw_hz: t.chroma_bw_khz * 1e3,
        channel_bw_hz: t.fm_channel_mhz * 1e6,
        noise: t.fm_noise,
        emphasis_db: t.emphasis_db,
        emphasis_hz: t.emphasis_mhz * 1e6,
        white_clip_ire: t.white_clip_ire,
        writing_speed: t.writing_speed_mps,
        extra_spacing: t.head_spacing_um * 1e-6,
        rf_gain: rf_transfer(t).carrier_fundamental(0.0),
        defects: defect_config(t, tr, p.deck.tape_speed, s),
        doc: t.dropout_compensation,
        doc_threshold_db: t.doc_threshold_db,
        // 検出の遅れはラインメモリで吸収する
        noise_bars: t.doc_noise_bars.then(|| Doc { delay: 0, ..doc_config(t, s.line_samples) }),
        gray_ire: t.doc_gray_ire,
        jitter: tr.jitter_samples,
        jitter_correlation: tr.jitter_correlation,
        wow: tr.wow_samples,
        wow_hz: tr.wow_hz,
        skew: tr.skew_samples,
    }
}

/// 記録・再生を `gens` 世代 (コンポーネントのままダビング) 繰り返す。特殊再生とトラッキングは最後のデッキだけに掛ける
#[allow(clippy::too_many_arguments)]
pub fn process<'a>(
    decks: &'a mut Vec<BetacamSim>,
    gens: usize,
    input: &'a VideoFrame,
    index: u64,
    p: &Params,
    s: &'static Standard,
    scan: Option<&TapeScan>,
    tracking: &[f32],
    dub_seed_step: u64,
) -> &'a VideoFrame {
    let c = tape_config(p, s);
    decks.resize_with(gens, || BetacamSim::new(s));
    let mut cur = input;
    for (g, deck) in decks.iter_mut().enumerate() {
        let last = g + 1 == gens;
        let mut rf = if last { tracking.to_vec() } else { Vec::new() };
        let mut skew: &[f32] = &[];
        let mut tracks = Vec::new();
        if let Some(scan) = scan.filter(|_| last) {
            let track = std::mem::take(&mut rf);
            rf = scan.rf.clone();
            rf.iter_mut().zip(&track).for_each(|(o, t)| *o *= t);
            skew = &scan.skew;
            tracks = scan.tracks(s, (index & 1) as u8);
        }
        deck.set_rf(&rf);
        deck.set_tracks(&tracks);
        cur = deck.process(cur, index, &c, &p.betacam, skew, p.seed ^ (g as u64).wrapping_mul(dub_seed_step));
    }
    cur
}

/// 出力端子の信号を作るエンコーダの設定。S 映像とコンポーネントは複合映像にしないので Y の帯域を狭めない。
/// コンポーネントは色差も狭めない (副搬送波に載せるのは計算の都合で、広い帯域のまま戻す)
pub fn output_encoder(p: &EncoderParams, separate: bool, component: bool) -> EncoderParams {
    let mut e = p.clone();
    if separate {
        e.luma_bw_mhz = e.luma_bw_mhz.max(OUT_LUMA_MHZ);
    }
    if component {
        (e.i_bw_mhz, e.q_bw_mhz, e.uv_bw_mhz) = (OUT_CHROMA_MHZ, OUT_CHROMA_MHZ, OUT_CHROMA_MHZ);
    }
    e
}

pub fn yiq_to_rgb(src: &YiqFrame, out: &mut VideoFrame) {
    for (px, &[y, i, q]) in out.data.chunks_exact_mut(3).zip(&src.data) {
        px[0] = y + 0.956 * i + 0.621 * q;
        px[1] = y - 0.272 * i - 0.647 * q;
        px[2] = y - 1.106 * i + 1.703 * q;
    }
}
