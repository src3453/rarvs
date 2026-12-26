//! 1 インチ Type C ([`rarvs_typec`]) をパイプラインにつなぐ: 共通のテープ設定の変換と、特殊再生の引き渡し。

use crate::params::Params;
use crate::tape::{Doc, TapeScan, defect_config, doc_config, rf_transfer};
use crate::timing::Standard;
use rarvs_composite::frame::Field;
use rarvs_typec::{TapeConfig, TypeCSim};

fn tape_config(p: &Params, s: &Standard) -> TapeConfig {
    let (t, tr) = (&p.tape, &p.transport);
    TapeConfig {
        fm_hz: [t.fm_sync_mhz * 1e6, t.fm_white_mhz.max(t.fm_sync_mhz + 0.1) * 1e6],
        bw_hz: t.luma_bw_mhz * 1e6,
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

/// 記録・再生を `gens` 世代 (コンポジットのままダビング) 繰り返す。特殊再生とトラッキングは最後のデッキだけに掛ける
pub fn process(decks: &mut Vec<TypeCSim>, gens: usize, field: &mut Field, p: &Params, scan: Option<&TapeScan>, tracking: &[f32], dub_seed_step: u64) {
    let std = field.std;
    let c = tape_config(p, std);
    decks.resize_with(gens, || TypeCSim::new(std));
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
            tracks = scan.tracks(std, field.parity);
        }
        deck.set_rf(&rf);
        deck.set_tracks(&tracks);
        deck.process(field, &c, &p.type_c, skew, p.seed ^ (g as u64).wrapping_mul(dub_seed_step));
    }
}
