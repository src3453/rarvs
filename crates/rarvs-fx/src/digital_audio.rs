//! デジタル音声 (DV・DVD・Video CD など) の誤りによる音の乱れ。
//!
//! アナログ録音と違い、デジタル方式の音声は少しずつ劣化しない。誤り訂正が追いつくうちは完全に
//! きれいで、訂正しきれなくなるとフレーム (ブロック) 単位でいきなり壊れる:
//!   - 無音: フレームを捨てて黙る (前後に「ブツッ」というクリックが出る)
//!   - 繰り返し: 直前のフレームをもう一度鳴らす・短い断片を回し続ける (「ダダダダ」)
//!   - ノイズ: 復号に失敗した符号語を無理にデコードして出る、大きさが乱れたバリバリ・ザーという音
//!
//! 誤りは `error_rate` [回/秒] で起き、起きると `burst_ms` を平均に数フレーム続く。
//! フレーム境界に揃えて始まり・終わる。

use rarvs_core::rng::Rng;

/// 誤りの種類ごとの重みと、起きる頻度などの設定
#[derive(Clone, Copy, Debug)]
pub struct DigitalSettings {
    /// 誤りの頻度 [回/秒]
    pub error_rate: f32,
    /// 1 回の誤りが続く時間の平均 [ms]
    pub burst_ms: f32,
    /// 音声フレームの長さ [ms] (DVD の AC-3 は 32 ms、DV は 1/29.97 s)
    pub frame_ms: f32,
    /// 無音・繰り返し・ノイズの相対的な重み
    pub mute: f32,
    pub repeat: f32,
    pub noise: f32,
}

const IMA_STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73,
    80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494,
    544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499,
    2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487,
    12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const IMA_INDEX: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
/// 3 bit 版 (大きさ 2 bit) のステップ調整。4 bit 版より選べる段数が少ないので速めに追従する
const IMA_INDEX_3: [i32; 4] = [-1, -1, 2, 4];

/// IMA ADPCM (1 サンプル 4 bit) の符号化と復号をつなげたもの。
/// 差分を 4 bit に量子化して送り、受け側が同じ予測器で復元するので、出てくる音は
/// 原音に粗い量子化ノイズ (大きな音ほど荒い) が乗ったものになる。
#[derive(Clone, Copy, Default)]
pub struct Adpcm {
    pred: i32,
    index: i32,
}

impl Adpcm {
    /// `bits` は 1 サンプルあたりの符号長 (3 または 4)
    pub fn process(&mut self, x: f32, bits: u32) -> f32 {
        if bits <= 3 {
            return self.process3(x);
        }
        let target = (x.clamp(-1.0, 1.0) * 32767.0) as i32;
        let step = IMA_STEPS[self.index as usize];
        let mut diff = target - self.pred;
        let mut code = 0i32;
        if diff < 0 {
            code = 8;
            diff = -diff;
        }
        let mut t = step;
        for bit in [4, 2, 1] {
            if diff >= t {
                code |= bit;
                diff -= t;
            }
            t >>= 1;
        }
        // 復号 (符号化側の予測器と同じ式)
        let mut dq = step >> 3;
        if code & 4 != 0 {
            dq += step;
        }
        if code & 2 != 0 {
            dq += step >> 1;
        }
        if code & 1 != 0 {
            dq += step >> 2;
        }
        self.pred = (self.pred + if code & 8 != 0 { -dq } else { dq }).clamp(-32768, 32767);
        self.index = (self.index + IMA_INDEX[(code & 7) as usize]).clamp(0, 88);
        self.pred as f32 / 32768.0
    }
}

impl Adpcm {
    /// 3 bit: 符号 1 bit + 大きさ 2 bit。差分は step の 1/4 〜 7/4 倍までしか動けない
    fn process3(&mut self, x: f32) -> f32 {
        let target = (x.clamp(-1.0, 1.0) * 32767.0) as i32;
        let step = IMA_STEPS[self.index as usize];
        let mut diff = target - self.pred;
        let mut code = 0i32;
        if diff < 0 {
            code = 4;
            diff = -diff;
        }
        if diff >= step {
            code |= 2;
            diff -= step;
        }
        if diff >= step >> 1 {
            code |= 1;
        }
        let mut dq = step >> 2;
        if code & 2 != 0 {
            dq += step;
        }
        if code & 1 != 0 {
            dq += step >> 1;
        }
        self.pred = (self.pred + if code & 4 != 0 { -dq } else { dq }).clamp(-32768, 32767);
        self.index = (self.index + IMA_INDEX_3[(code & 3) as usize]).clamp(0, 88);
        self.pred as f32 / 32768.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Mute,
    Repeat,
    Noise,
}

pub struct DigitalGlitch {
    s: DigitalSettings,
    rng: Rng,
    /// 1 フレームのサンプル数 (チャンネルあたり)
    frame_len: usize,
    /// フレーム内の位置
    pos: usize,
    /// 誤りが続くフレームの残り数 (0 = 正常)
    burst_left: u32,
    kind: Kind,
    /// 直前に正常だった 1 フレーム分 (インターリーブ) の循環バッファ
    hist: Vec<f32>,
    hist_w: usize,
    /// 繰り返しで回す断片 (インターリーブ)
    loop_buf: Vec<f32>,
    loop_r: usize,
    /// ノイズ: 小ブロックごとの破損マスクの桁数 (0 = 変更なし、16 = 全ビット乱数)
    sub_left: usize,
    sub_bits: u32,
    sub_random: bool,
    sub_gain: f32,
}

/// ノイズ破損の小ブロック長 (サンプル)
const SUB_LEN: usize = 48;

impl DigitalGlitch {
    pub fn new(s: DigitalSettings, sample_rate: u32, seed: u64) -> Self {
        let frame_len = ((s.frame_ms.clamp(1.0, 200.0) * 1e-3) * sample_rate as f32)
            .round()
            .max(8.0) as usize;
        Self {
            s,
            rng: Rng::new(seed ^ 0xD161_7A1A),
            frame_len,
            pos: 0,
            burst_left: 0,
            kind: Kind::Mute,
            hist: vec![0.0; frame_len * 2],
            hist_w: 0,
            loop_buf: vec![0.0; frame_len * 2],
            loop_r: 0,
            sub_left: 0,
            sub_bits: 0,
            sub_random: false,
            sub_gain: 1.0,
        }
    }

    fn pick_kind(&mut self) -> Kind {
        let w = [self.s.mute.max(0.0), self.s.repeat.max(0.0), self.s.noise.max(0.0)];
        let total: f32 = w.iter().sum();
        if total <= 0.0 {
            return Kind::Mute;
        }
        let mut x = self.rng.uniform() * total;
        for (k, wi) in [Kind::Mute, Kind::Repeat, Kind::Noise].into_iter().zip(w) {
            if x < wi {
                return k;
            }
            x -= wi;
        }
        Kind::Noise
    }

    /// フレーム境界: 次のフレームが正常か、誤りかを決める
    fn start_frame(&mut self) {
        let frame_s = self.s.frame_ms.clamp(1.0, 200.0) * 1e-3;
        if self.burst_left == 0 {
            if self.rng.uniform() < (self.s.error_rate.max(0.0) * frame_s).min(1.0) {
                // 1 フレーム以上、指数分布の長さ
                let extra = self.rng.exponential((self.s.burst_ms.max(0.0) * 1e-3 / frame_s - 1.0).max(0.0));
                self.burst_left = 1 + extra as u32;
                self.begin_burst();
            }
        } else {
            self.burst_left -= 1;
            if self.burst_left > 0 {
                // 続く間はフレームごとに種類が変わることがある
                if self.rng.uniform() < 0.35 {
                    let k = self.pick_kind();
                    self.set_kind(k);
                }
            }
        }
    }

    fn begin_burst(&mut self) {
        let k = self.pick_kind();
        self.set_kind(k);
    }

    fn set_kind(&mut self, k: Kind) {
        self.kind = k;
        if k == Kind::Repeat {
            // 直前の 1 フレームを取り出し、フレーム全体か短い断片を回す
            let n = self.frame_len;
            let frac = [1usize, 1, 2, 4, 8][(self.rng.next_u64() % 5) as usize];
            let len = (n / frac).max(4);
            self.loop_buf.clear();
            // hist_w は次に書く位置 = 最も古いサンプル。末尾 len フレームを時系列で取り出す
            for i in 0..len {
                let at = (self.hist_w + (n - len + i) * 2) % (n * 2);
                self.loop_buf.push(self.hist[at]);
                self.loop_buf.push(self.hist[at + 1]);
            }
            self.loop_r = 0;
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(2) {
            if self.pos == 0 {
                self.start_frame();
            }
            self.pos += 1;
            if self.pos >= self.frame_len {
                self.pos = 0;
            }
            if self.burst_left == 0 {
                self.hist[self.hist_w] = frame[0];
                self.hist[self.hist_w + 1] = frame[1];
                self.hist_w = (self.hist_w + 2) % self.hist.len();
                continue;
            }
            match self.kind {
                Kind::Mute => {
                    frame[0] = 0.0;
                    frame[1] = 0.0;
                }
                Kind::Repeat => {
                    frame[0] = self.loop_buf[self.loop_r];
                    frame[1] = self.loop_buf[self.loop_r + 1];
                    self.loop_r = (self.loop_r + 2) % self.loop_buf.len();
                }
                Kind::Noise => {
                    if self.sub_left == 0 {
                        self.sub_left = SUB_LEN;
                        // 破損の強さを小ブロックごとに変える: 軽い崩れから全ビットの乱数まで
                        let r = self.rng.uniform();
                        self.sub_random = r < 0.3;
                        self.sub_bits = 6 + (self.rng.next_u64() % 11) as u32;
                        // 復号の大きさの係数が狂うと、ブロック全体のゲインが跳ねる
                        self.sub_gain = 2f32.powf(self.rng.uniform() * 6.0 - 4.0);
                    }
                    self.sub_left -= 1;
                    for s in frame.iter_mut() {
                        let v = if self.sub_random {
                            (self.rng.uniform() * 2.0 - 1.0) * self.sub_gain.min(1.0)
                        } else {
                            // 16 bit 整数とみなして下位 sub_bits ビットを乱数で反転
                            let i = (s.clamp(-1.0, 1.0) * 32767.0) as i16 as u16;
                            let mask = (self.rng.next_u64() as u16) & ((1u32 << self.sub_bits) - 1) as u16;
                            (((i ^ mask) as i16) as f32 / 32768.0) * self.sub_gain.max(0.5)
                        };
                        *s = v.clamp(-1.0, 1.0);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(mute: f32, repeat: f32, noise: f32) -> DigitalSettings {
        DigitalSettings { error_rate: 8.0, burst_ms: 80.0, frame_ms: 32.0, mute, repeat, noise }
    }

    fn ramp(n: usize) -> Vec<f32> {
        (0..n).flat_map(|i| [0.3 * (i as f32 * 0.05).sin(); 2]).collect()
    }

    #[test]
    fn no_errors_is_transparent() {
        let mut s = settings(1.0, 1.0, 1.0);
        s.error_rate = 0.0;
        let src = ramp(48000);
        let mut v = src.clone();
        DigitalGlitch::new(s, 48000, 1).process(&mut v);
        assert_eq!(v, src);
    }

    #[test]
    fn adpcm_is_close_but_not_exact() {
        let src: Vec<f32> = (0..4800).map(|i| 0.4 * (i as f32 * 0.07).sin()).collect();
        let mut a = Adpcm::default();
        let out: Vec<f32> = src.iter().map(|x| a.process(*x, 4)).collect();
        let err = src.iter().zip(&out).skip(200).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 0.05, "tracks signal: {err}");
        // 3 bit は 4 bit より粗い
        let mut a3 = Adpcm::default();
        let out3: Vec<f32> = src.iter().map(|x| a3.process(*x, 3)).collect();
        let rms = |o: &[f32]| (src.iter().zip(o).skip(200).map(|(a, b)| (a - b).powi(2)).sum::<f32>()).sqrt();
        assert!(rms(&out3) < 0.5 && rms(&out3) > rms(&out), "3-bit coarser: {} vs {}", rms(&out3), rms(&out));
        assert!(src.iter().zip(&out).any(|(a, b)| (a - b).abs() > 1e-4), "should add quantization noise");
    }

    #[test]
    fn mute_produces_digital_silence() {
        let src = ramp(48000 * 4);
        let mut v = src.clone();
        DigitalGlitch::new(settings(1.0, 0.0, 0.0), 48000, 2).process(&mut v);
        let silent = v.chunks(2).filter(|f| f[0] == 0.0 && f[1] == 0.0).count();
        assert!(silent > 2000, "should have muted spans: {silent}");
        // 無音以外は元のまま
        assert!(v.iter().zip(&src).all(|(a, b)| *a == 0.0 || a == b));
    }

    #[test]
    fn repeat_replays_previous_audio() {
        let src = ramp(48000 * 4);
        let mut v = src.clone();
        DigitalGlitch::new(settings(0.0, 1.0, 0.0), 48000, 3).process(&mut v);
        let changed = v.iter().zip(&src).filter(|(a, b)| a != b).count();
        assert!(changed > 2000, "should have repeated spans: {changed}");
        // 繰り返しは元の音から出たサンプルだけを使う (新しい値は出ない)
        let known: std::collections::HashSet<u32> = src.iter().map(|x| x.to_bits()).collect();
        assert!(v.iter().all(|x| *x == 0.0 || known.contains(&x.to_bits())));
    }

    #[test]
    fn noise_stays_in_range_and_differs() {
        let src = ramp(48000 * 4);
        let mut v = src.clone();
        DigitalGlitch::new(settings(0.0, 0.0, 1.0), 48000, 4).process(&mut v);
        assert!(v.iter().all(|x| x.is_finite() && x.abs() <= 1.5));
        assert!(v.iter().zip(&src).filter(|(a, b)| a != b).count() > 2000);
    }
}
