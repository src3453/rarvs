//! 番組に付けた音楽。曲と作者は `assets/music/SOURCES.md` を参照。
//!
//! 番組の音は好きな時刻から読むので、先に全部を復号しておく。1 曲 1 秒も掛からないが、選局で
//! 待たせないように別のスレッドで行い、終わるまでは無音を返す。

use std::sync::{Arc, OnceLock};

macro_rules! song {
    ($file:literal) => {
        include_bytes!(concat!("../../assets/music/", $file, ".mp3"))
    };
}

pub const HAIRCOMB_DISCO: &[u8] = song!("haircomb-disco");
pub const ISO_9660: &[u8] = song!("iso-9660");
pub const TOMORROW: &[u8] = song!("tomorrow");
pub const AIRWAYS: &[u8] = song!("airways");
pub const PONDERING: &[u8] = song!("pondering");
pub const UNTITLED_05: &[u8] = song!("05");

/// どの曲も 48 kHz ステレオにしてある
const RATE: usize = 48_000;
/// 曲の間 [サンプル]
const GAP: usize = RATE * 2;

/// 並べた曲を、間を空けて繰り返す
pub struct Music(Arc<OnceLock<Vec<[i16; 2]>>>);

impl Music {
    pub fn new(songs: &'static [&'static [u8]]) -> Self {
        let slot = Arc::new(OnceLock::new());
        let out = slot.clone();
        let work = move || {
            let _ = out.set(decode(songs));
        };
        // 試験では、復号が終わってから返す
        if cfg!(test) {
            work();
        } else {
            std::thread::spawn(work);
        }
        Self(slot)
    }

    /// 時刻 `t` [秒] の音 (左右、-1..1)
    pub fn sample(&self, t: f64) -> [f32; 2] {
        let Some(pcm) = self.0.get().filter(|p| !p.is_empty()) else { return [0.0; 2] };
        pcm[(t * RATE as f64).round() as usize % pcm.len()].map(|v| v as f32 / 32768.0)
    }
}

fn decode(songs: &[&[u8]]) -> Vec<[i16; 2]> {
    let mut out = Vec::new();
    for song in songs {
        let mut reader = nanomp3::SliceReader::<i16>::new(song);
        let mut block = [0i16; 8192];
        while let Ok(n @ 1..) = reader.read(&mut block) {
            out.extend(block[..n].chunks_exact(2).map(|s| [s[0], s[1]]));
        }
        out.resize(out.len() + GAP, [0; 2]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_decode_whole() {
        for (song, seconds) in [(HAIRCOMB_DISCO, 109.7), (ISO_9660, 107.8), (TOMORROW, 149.3), (AIRWAYS, 216.0), (PONDERING, 163.2), (UNTITLED_05, 68.0)] {
            let got = (decode(&[song]).len() - GAP) as f64 / RATE as f64;
            assert!((got - seconds).abs() < 0.1, "{got} / {seconds}");
        }
    }
}
