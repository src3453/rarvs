//! 実行ファイルに埋め込んだ素材。出典と加工は assets/SOURCES.md。

use crate::grain::{GrainParams, GrainTable};
use crate::layers::LoopSet;
use crate::{SAMPLE_RATE, wav};
use std::sync::{Arc, OnceLock};

/// ドラムの素材を録音したデッキ (PAL) の回転数 [回/秒]
const DRUM_HZ: f32 = 25.0;
/// 走行・サーチの素材を録音したデッキ (NTSC) の回転数 [回/秒]
const NTSC_HZ: f32 = 30.0 / 1.001;

/// 単発の音
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// カセットを入れ、引き込まれて下りる
    Insert,
    /// テープを引き出してドラムに巻く
    Load,
    /// テープをカセットに戻す
    Unload,
    /// カセットが上がって出る
    Eject,
    /// 動作の切り替え
    Clunk1,
    Clunk2,
    Clunk3,
}

impl Shot {
    pub const ALL: [Self; 7] = [Self::Insert, Self::Load, Self::Unload, Self::Eject, Self::Clunk1, Self::Clunk2, Self::Clunk3];
    pub const CLUNKS: [Self; 3] = [Self::Clunk1, Self::Clunk2, Self::Clunk3];

    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Insert => include_bytes!("../assets/cassette_insert.wav"),
            Self::Load => include_bytes!("../assets/tape_load.wav"),
            Self::Unload => include_bytes!("../assets/tape_unload.wav"),
            Self::Eject => include_bytes!("../assets/cassette_eject.wav"),
            Self::Clunk1 => include_bytes!("../assets/mode_clunk_1.wav"),
            Self::Clunk2 => include_bytes!("../assets/mode_clunk_2.wav"),
            Self::Clunk3 => include_bytes!("../assets/mode_clunk_3.wav"),
        }
    }

    /// 長さ [秒]。素材を読み込まずに求める (ヘッダは 44 バイト)
    pub fn seconds(self) -> f32 {
        ((self.bytes().len() - 44) / 2) as f32 / SAMPLE_RATE as f32
    }
}

#[derive(Clone, Debug)]
pub struct Assets {
    pub loops: LoopSet,
    /// `Shot` の順
    pub shots: [Arc<[f32]>; Shot::ALL.len()],
}

impl Assets {
    /// 初めて呼んだときにつなぎ目の表を作る (数百 ms かかる)
    pub fn get() -> &'static Self {
        static ASSETS: OnceLock<Assets> = OnceLock::new();
        ASSETS.get_or_init(|| {
            let read = |b: &[u8]| wav::parse(b).expect("埋め込んだ素材");
            let table = |b: &'static [u8], hz: f32| {
                let p = GrainParams { period_s: 1.0 / hz, ..Default::default() };
                move || Arc::new(GrainTable::new(read(b), p).expect("埋め込んだ素材"))
            };
            std::thread::scope(|s| {
                let drum = s.spawn(table(include_bytes!("../assets/drum.wav"), DRUM_HZ));
                let play = s.spawn(table(include_bytes!("../assets/play.wav"), NTSC_HZ));
                let search = table(include_bytes!("../assets/search.wav"), NTSC_HZ)();
                Assets {
                    loops: LoopSet { drum: drum.join().unwrap(), drum_hz: DRUM_HZ, play: play.join().unwrap(), search },
                    shots: Shot::ALL.map(|s| read(s.bytes()).into()),
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_loops_can_be_split_into_grains() {
        let a = Assets::get();
        for t in [&a.loops.drum, &a.loops.play, &a.loops.search] {
            assert!(!t.is_simple_loop());
        }
    }

    /// 待ち時間を抑えるために決めた上限と、待ちの計算に使う長さ
    #[test]
    fn shots_are_within_their_limits() {
        for (shot, x) in Shot::ALL.iter().zip(&Assets::get().shots) {
            let limit = match shot {
                Shot::Insert | Shot::Load | Shot::Eject => 1.5,
                Shot::Unload => 1.0,
                _ => 0.4,
            };
            assert!(shot.seconds() <= limit + 1e-3, "{shot:?}: {}", shot.seconds());
            assert_eq!(x.len(), (shot.seconds() * SAMPLE_RATE as f32).round() as usize);
        }
    }
}
