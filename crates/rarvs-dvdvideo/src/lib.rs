//! DVD-Video のシミュレーション。
//!
//! - 映像は実際の MPEG-2 エレメンタリストリームとして符号化する (I/P/B、フレーム/フィールド動き補償、4:2:0、720×480/576)
//! - ディスクの傷・読み取り誤りをビットストリームに与え、デコーダはスライスから再同期して修整する
//! - プレイヤーの映像出力 (DAC・色差アップサンプリング) を経て、受像機への接続
//!   ([`crate::DvdOutput`] = コンポジット / S 映像 / コンポーネント / HDMI) に渡す
//!
//! アナログ接続そのもの (同期・バースト・Y/C 分離・受像機) は `rarvs-composite` の
//! 既存の経路が担当する。このクレートはプレイヤーが作る YCbCr までを返す。

pub mod disc;
#[cfg(feature = "gpu")]
pub mod gpu;
pub use rarvs_mpeg2 as mpeg2;
pub mod codec;
pub mod params;
mod player;

pub use codec::{Decoder, DvdVideoCodec, Encoder};
pub use params::{DvdAspect, DvdRateMode, DvdVideoParams};

use mpeg2::{CodecFormat, Yuv420};
use rarvs_composite::params::{CableParams, DecoderParams};
use rarvs_core::rng::Rng;
use rarvs_core::video::VideoFrame;
use rayon::prelude::*;

/// MPEG-2 符号化に必要なタイミング。
#[derive(Clone, Copy, Debug)]
pub struct DvdFormat {
    pub active_width: usize,
    pub frame_lines: usize,
    /// フィールド周波数 [Hz] (NTSC 59.94 / PAL 50)
    pub field_rate: f32,
    pub pal: bool,
}

impl DvdFormat {
    pub const fn image_size(self) -> (usize, usize) {
        (self.active_width, self.frame_lines)
    }

    pub fn frame_rate(self) -> f32 {
        self.field_rate / 2.0
    }

    fn codec(self, video: DvdVideoCodec, aspect: DvdAspect) -> CodecFormat {
        let (num, den) = if self.pal { (25, 1) } else { (30000, 1001) };
        let (width, height) = match video {
            DvdVideoCodec::Mpeg2 => (720, self.frame_lines),
            DvdVideoCodec::Mpeg1 => (352, self.frame_lines / 2),
        };
        CodecFormat {
            width,
            height,
            frame_rate: if self.pal { 25 } else { 30 },
            frame_rate_num: num,
            frame_rate_den: den,
            pal: self.pal,
            aspect: aspect.ratio(),
        }
    }
}

/// プレイヤーから受像機への映像接続。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DvdOutput {
    /// コンポジット (映像端子 1 本)
    #[default]
    Composite,
    /// S 映像 (Y/C 分離)
    SVideo,
    /// コンポーネント (Y, Pb, Pr)
    Component,
    /// ダイレクト (HDMI)。アナログの符号化を通さない
    Direct,
}

/// 直前のフレームの符号化・ディスク・復号の状態。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DvdStats {
    /// 符号化したビット数
    pub bits: u64,
    /// 量子化スケール (1..31)
    pub q: u32,
    pub intra: bool,
    /// GOP 内の位置
    pub gop_pos: u32,
    /// ディスクで発生した誤りイベント数
    pub read_errors: u32,
    /// 復号できず修整したマクロブロック数
    pub lost_mbs: u32,
    /// スライスの復号エラー数
    pub decode_errors: u32,
}

pub struct DvdSim {
    format: DvdFormat,
    codec: CodecFormat,
    video: DvdVideoCodec,
    aspect: DvdAspect,
    encoder: Encoder,
    decoder: Decoder,
    weave: VideoFrame,
    has_weave: bool,
    /// プレイヤーの RGB 出力 (同じ復号フレームではフィールド間で使い回す)
    player_out: VideoFrame,
    /// プレイヤー出力を作ったときの条件 (DAC のビット数・色差補間・ダイレクト接続か)
    player_key: Option<(u8, bool, bool)>,
    /// 受像機までの接続を通した最終出力
    out: VideoFrame,
    last_yuv: Option<Yuv420>,
    /// 復号済みで表示待ちのフレーム (B フレームの並べ替え)
    display: std::collections::VecDeque<Yuv420>,
    /// 符号化したピクチャ数 (ディスク誤りの乱数系列)
    pictures: u64,
    last_frame: Option<u64>,
    connection: Option<(DvdOutput, player::Connection)>,
    /// 受像機 (NTSC/PAL デコーダ) の設定。GUI の NTSC デコーダ設定をそのまま使う
    receiver: DecoderParams,
    cable: CableParams,
    #[cfg(feature = "gpu")]
    gpu: Option<gpu::GpuDvd>,
    pub stats: DvdStats,
}

impl DvdSim {
    pub fn new(format: DvdFormat) -> Self {
        let video = DvdVideoCodec::Mpeg2;
        let aspect = DvdAspect::FourThree;
        let codec = format.codec(video, aspect);
        Self {
            format,
            codec,
            video,
            aspect,
            encoder: Encoder::new(codec, video),
            decoder: Decoder::new(codec, video),
            weave: VideoFrame::new(format.active_width, format.frame_lines),
            has_weave: false,
            player_out: VideoFrame::new(format.active_width, format.frame_lines),
            player_key: None,
            out: VideoFrame::new(format.active_width, format.frame_lines),
            last_yuv: None,
            display: std::collections::VecDeque::new(),
            pictures: 0,
            last_frame: None,
            connection: None,
            receiver: DecoderParams::default(),
            cable: CableParams::default(),
            #[cfg(feature = "gpu")]
            gpu: None,
            stats: DvdStats::default(),
        }
    }

    /// 画素単位の重い処理 (RGB→YUV 変換・プレイヤー出力・動き探索) を GPU で行う。
    /// アナログ接続 (コンポジット / S 映像 / コンポーネント) は CPU のまま。
    #[cfg(feature = "gpu")]
    pub fn with_gpu(mut self, ctx: &rarvs_composite::GpuContext) -> Self {
        if self.video == DvdVideoCodec::Mpeg2 {
            self.gpu = Some(gpu::GpuDvd::new(ctx, self.format, self.codec));
        }
        self
    }

    /// 受像機 (NTSC/PAL デコーダ) の設定を反映する。アナログ接続
    /// (コンポジット / S 映像 / コンポーネント) の復調に使う。
    pub fn set_decoder_params(&mut self, dec: &DecoderParams) {
        if self.receiver != *dec {
            self.receiver = dec.clone();
        }
    }

    /// 受像機までの AV ケーブルのノイズを反映する (アナログ接続のとき)
    pub fn set_cable_params(&mut self, cable: &CableParams) {
        self.cable = *cable;
    }

    /// GPU の経路を使っているか。
    pub fn on_gpu(&self) -> bool {
        #[cfg(feature = "gpu")]
        {
            self.video == DvdVideoCodec::Mpeg2 && self.gpu.is_some()
        }
        #[cfg(not(feature = "gpu"))]
        {
            false
        }
    }

    /// 1 フィールドぶんディスクから再生する。返す画像はフレーム全体。
    pub fn process(
        &mut self,
        input: &VideoFrame,
        parity: u8,
        frame: u64,
        p: &DvdVideoParams,
        seed: u64,
        output: DvdOutput,
    ) -> &VideoFrame {
        self.select_codec(p.video);
        self.select_aspect(p.aspect);
        let (aw, h) = self.format.image_size();
        assert_eq!((input.width, input.height), (aw, h));
        if self.has_weave {
            for row in (parity as usize..h).step_by(2) {
                let r = row * aw * 3..(row + 1) * aw * 3;
                self.weave.data[r.clone()].copy_from_slice(&input.data[r]);
            }
        } else {
            self.weave.data.copy_from_slice(&input.data);
            self.has_weave = true;
        }
        let encode_now =
            self.last_frame.is_none() || (parity == 1 && self.last_frame != Some(frame));
        let mut fresh_output = false;
        if encode_now {
            #[cfg(feature = "gpu")]
            let src = match &mut self.gpu {
                Some(g) if self.video == DvdVideoCodec::Mpeg2 => g.rgb_to_yuv(&self.weave),
                _ => video_to_yuv(&self.weave, self.format.active_width, self.codec),
            };
            #[cfg(not(feature = "gpu"))]
            let src = video_to_yuv(&self.weave, self.format.active_width, self.codec);
            // GPU の動き探索はフレーム予測の P だけ。B とフィールド予測は
            // 読み戻しの分だけ損なので CPU の並列探索に任せる。
            #[cfg(feature = "gpu")]
            let vectors = {
                let kind = self.encoder.next_kind(p);
                if self.encoder.is_mpeg2()
                    && self.gpu.is_some()
                    && kind == mpeg2::PictureKind::P
                    && !p.field_motion
                    && let Some(reference) = self.encoder.reference()
                {
                    Some(self.gpu.as_mut().unwrap().motion_vectors(
                        &src.y,
                        &reference.y,
                        p.motion_search,
                    ))
                } else {
                    None
                }
            };
            #[cfg(not(feature = "gpu"))]
            let vectors: Option<&[mpeg2::MotionVector]> = None;

            let frames = self.encoder.push_with_vectors(&src, p, vectors.as_deref());
            let first = frames.first().map(|e| (e.q, e.intra, e.gop_pos));
            let fps = self.format.frame_rate().max(1.0);
            let mut anchor = None;
            let mut display = Vec::with_capacity(frames.len());
            let mut bits = 0u64;
            let mut read_errors = 0u32;
            let mut lost = 0u32;
            let mut errors = 0u32;
            for mut encoded in frames {
                bits += encoded.bits;
                let mut rng = Rng::derive(seed, self.pictures, 0, STREAM_DVD);
                self.pictures += 1;
                read_errors += disc::apply(&mut encoded.data, p, &mut rng, fps);
                let decoded = self.decoder.decode(&encoded.data, p.concealment);
                let (yuv, l, e) = match decoded {
                    Some(d) => (d.yuv, d.concealed_mbs, d.errors),
                    None => {
                        let yuv = self
                            .last_yuv
                            .clone()
                            .unwrap_or_else(|| encoded.recon.clone());
                        (
                            yuv,
                            (self.codec.mb_width() * self.codec.mb_height()) as u32,
                            1,
                        )
                    }
                };
                lost += l;
                errors += e;
                if encoded.kind == mpeg2::PictureKind::B {
                    display.push(yuv);
                } else {
                    anchor = Some(yuv);
                }
            }
            if let Some(a) = anchor {
                display.push(a);
            }
            self.display.extend(display);
            if let Some(yuv) = self.display.pop_front() {
                self.last_yuv = Some(yuv);
                fresh_output = true;
            }
            if let Some((q, intra, gop_pos)) = first {
                self.stats = DvdStats {
                    bits,
                    q,
                    intra,
                    gop_pos,
                    read_errors,
                    lost_mbs: lost,
                    decode_errors: errors,
                };
            }
            self.last_frame = Some(frame);
        }
        // プレイヤーの RGB は同じ復号フレームなら両フィールドで同じ。作った条件が変わったときだけ作り直す
        let direct = output == DvdOutput::Direct;
        let key = (p.dac_bits, p.chroma_interpolation, direct);
        if (fresh_output || self.player_key != Some(key)) && self.last_yuv.is_some() {
            let yuv = self.last_yuv.as_ref().unwrap();
            #[cfg(feature = "gpu")]
            match &mut self.gpu {
                Some(g) if self.video == DvdVideoCodec::Mpeg2 => {
                    g.yuv_to_rgb(yuv, &mut self.player_out, p, output)
                }
                _ => player::write(
                    yuv,
                    &mut self.player_out,
                    self.format.active_width,
                    p,
                    output,
                ),
            }
            #[cfg(not(feature = "gpu"))]
            player::write(
                yuv,
                &mut self.player_out,
                self.format.active_width,
                p,
                output,
            );
            self.player_key = Some(key);
        }
        if direct {
            return &self.player_out;
        }
        if self.connection.as_ref().is_none_or(|(m, _)| *m != output) {
            self.connection = Some((output, player::Connection::new(self.format.pal, output)));
        }
        let index = frame * 2 + parity as u64;
        let (cw, ch) = {
            let (_, conn) = self.connection.as_ref().unwrap();
            conn.size()
        };
        let mut analog = VideoFrame::new(cw, ch);
        player::resample_h(&self.player_out, cw, &mut analog);
        let (_, conn) = self.connection.as_mut().unwrap();
        let rgba = conn.process(&analog, parity, index, output, &self.receiver, &self.cable, seed);
        player::rgba_to_video(rgba, &mut analog);
        player::resample_h(&analog, self.format.active_width, &mut self.out);
        &self.out
    }

    pub fn stats(&self) -> DvdStats {
        self.stats
    }

    /// パラメータの映像コーデックが変わったら符号化・復号の状態を作り直す。
    fn select_codec(&mut self, video: DvdVideoCodec) {
        if self.video == video {
            return;
        }
        self.video = video;
        self.rebuild();
    }

    /// ディスクの画面比が変わったら sequence header を作り直す。
    fn select_aspect(&mut self, aspect: DvdAspect) {
        if self.aspect == aspect {
            return;
        }
        self.aspect = aspect;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.codec = self.format.codec(self.video, self.aspect);
        self.encoder = Encoder::new(self.codec, self.video);
        self.decoder = Decoder::new(self.codec, self.video);
        self.display.clear();
        self.last_yuv = None;
        self.last_frame = None;
        self.player_key = None;
        self.stats = DvdStats::default();
    }
}

const STREAM_DVD: u64 = 0x4456_4456_4944_454f;

/// 入力 RGB (active_width × frame_lines) をコーデックの YCbCr 4:2:0 にする。
/// MPEG-2 は 720×480/576 のまま、MPEG-1 は 352×240/288 へ縮小する。
fn video_to_yuv(input: &VideoFrame, aw: usize, f: CodecFormat) -> Yuv420 {
    let w = f.width;
    let h = f.height;
    let ah = input.height;
    let mut yuv = Yuv420::new(w, h);
    let mut u = vec![0f32; w * h];
    let mut v = vec![0f32; w * h];
    let sx = aw as f32 / w as f32;
    let sy = ah as f32 / h as f32;
    yuv.y
        .par_chunks_mut(w)
        .zip(u.par_chunks_mut(w))
        .zip(v.par_chunks_mut(w))
        .enumerate()
        .for_each(|(y, ((yr, ur), vr))| {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (ah - 1) as f32);
            let y0 = fy as usize;
            let y1 = (y0 + 1).min(ah - 1);
            let ty = fy - y0 as f32;
            for x in 0..w {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (aw - 1) as f32);
                let x0 = fx as usize;
                let x1 = (x0 + 1).min(aw - 1);
                let tx = fx - x0 as f32;
                let mut rgb = [0f32; 3];
                for (c, o) in rgb.iter_mut().enumerate() {
                    let get = |px: usize, py: usize| input.data[(py * aw + px) * 3 + c];
                    let a = get(x0, y0);
                    let b = get(x1, y0);
                    let cc = get(x0, y1);
                    let d = get(x1, y1);
                    *o = (a + (b - a) * tx) * (1.0 - ty) + (cc + (d - cc) * tx) * ty;
                }
                let [r, g, b] = rgb;
                let yy = 0.299 * r + 0.587 * g + 0.114 * b;
                yr[x] = (16.0 + 219.0 * yy).round().clamp(1.0, 254.0) as u8;
                ur[x] = 128.0 + 224.0 * (b - yy) / 1.772;
                vr[x] = 128.0 + 224.0 * (r - yy) / 1.402;
            }
        });
    let cw = w / 2;
    yuv.cb
        .par_chunks_mut(cw)
        .zip(yuv.cr.par_chunks_mut(cw))
        .enumerate()
        .for_each(|(cy, (cbr, crr))| {
            for cx in 0..cw {
                let mut su = 0.0;
                let mut sv = 0.0;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let i = (cy * 2 + dy) * w + cx * 2 + dx;
                        su += u[i];
                        sv += v[i];
                    }
                }
                cbr[cx] = (su * 0.25).round().clamp(0.0, 255.0) as u8;
                crr[cx] = (sv * 0.25).round().clamp(0.0, 255.0) as u8;
            }
        });
    yuv
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(w: usize, h: usize, shift: usize) -> VideoFrame {
        let mut f = VideoFrame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let boxed = (x + shift) % 320 < 120 && (y + shift / 2) % 240 < 100;
                let (r, g, b) = if boxed {
                    (0.9, 0.2, 0.1)
                } else {
                    (0.1, 0.6, 0.25)
                };
                f.data[i] = r;
                f.data[i + 1] = g;
                f.data[i + 2] = b;
            }
        }
        f
    }

    fn psnr(a: &VideoFrame, b: &VideoFrame) -> f64 {
        let mut se = 0.0;
        for (x, y) in a.data.iter().zip(&b.data) {
            let d = *x as f64 - *y as f64;
            se += d * d;
        }
        let mse = se / a.data.len() as f64;
        if mse <= 0.0 {
            f64::INFINITY
        } else {
            10.0 * (1.0 / mse).log10()
        }
    }

    fn run(mode: DvdOutput) -> VideoFrame {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        let mut sim = DvdSim::new(f);
        let p = DvdVideoParams {
            bitrate_kbps: 8000.0,
            gop_frames: 15,
            ..DvdVideoParams::default()
        };
        let src = scene(754, 480, 0);
        let mut out = VideoFrame::new(754, 480);
        for i in 0..4u64 {
            out.data
                .copy_from_slice(&sim.process(&src, (i & 1) as u8, i / 2, &p, 7, mode).data);
        }
        out
    }

    #[test]
    fn connections_differ_and_stay_close() {
        let direct = run(DvdOutput::Direct);
        let composite = run(DvdOutput::Composite);
        let svideo = run(DvdOutput::SVideo);
        let component = run(DvdOutput::Component);
        assert!(psnr(&direct, &composite) > 18.0);
        assert!(psnr(&direct, &svideo) > 22.0);
        assert!(psnr(&direct, &component) > 20.0);
        // コンポジットは Y/C 分離のクロスカラーで S 映像より差が出る
        assert!(psnr(&direct, &composite) < psnr(&direct, &svideo));
    }

    #[test]
    fn analog_accepts_pipeline_width() {
        let f = DvdFormat {
            active_width: 720,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        let mut sim = DvdSim::new(f);
        let p = DvdVideoParams::default();
        let src = scene(720, 480, 0);
        let a = sim
            .process(&src, 0, 0, &p, 3, DvdOutput::Composite)
            .data
            .clone();
        let b = sim
            .process(&src, 1, 0, &p, 3, DvdOutput::Composite)
            .data
            .clone();
        assert_eq!(a.len(), 720 * 480 * 3);
        assert_ne!(a, b);
    }

    #[test]
    fn pal_dvd_runs() {
        let f = DvdFormat {
            active_width: 922,
            frame_lines: 576,
            field_rate: 50.0,
            pal: true,
        };
        let mut sim = DvdSim::new(f);
        let p = DvdVideoParams::default();
        let src = scene(922, 576, 0);
        let direct = sim
            .process(&src, 0, 0, &p, 5, DvdOutput::Direct)
            .data
            .clone();
        let composite = sim
            .process(&src, 0, 0, &p, 5, DvdOutput::Composite)
            .data
            .clone();
        assert_eq!(direct.len(), 922 * 576 * 3);
        assert_eq!(composite.len(), 922 * 576 * 3);
        assert_ne!(direct, composite);
    }

    #[test]
    fn heavy_disc_damage_does_not_panic() {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        let mut sim = DvdSim::new(f);
        let p = DvdVideoParams {
            scratch_rate: 400.0,
            scratch_length: 2000.0,
            scratch_density: 0.8,
            ecc: false,
            ..DvdVideoParams::default()
        };
        let src = scene(754, 480, 0);
        for i in 0..4u64 {
            let out = sim.process(&src, (i & 1) as u8, i / 2, &p, 11, DvdOutput::Direct);
            assert_eq!((out.width, out.height), (754, 480));
        }
        assert!(sim.stats().read_errors > 0);
    }

    fn b_field_params() -> DvdVideoParams {
        DvdVideoParams {
            bitrate_kbps: 8000.0,
            gop_frames: 9,
            motion_search: 8,
            b_frames: 2,
            field_motion: true,
            ..DvdVideoParams::default()
        }
    }

    /// 16:9 ディスクの sequence header は aspect_ratio_information = 3 (16:9) になる。
    #[test]
    fn disc_aspect_is_written_in_sequence_header() {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        for (aspect, code) in [(DvdAspect::FourThree, 2u8), (DvdAspect::SixteenNine, 3)] {
            let codec = f.codec(DvdVideoCodec::Mpeg2, aspect);
            let mut enc = mpeg2::Encoder::new(codec);
            let p = mpeg2::EncodeParams::from(&DvdVideoParams::default());
            let src = video_to_yuv(&scene(754, 480, 0), 754, codec);
            let out = enc.push(&src, &p).remove(0);
            let pos = out
                .data
                .windows(4)
                .position(|w| w == [0, 0, 1, 0xB3])
                .expect("sequence header");
            // width 12 bit, height 12 bit の後ろの 4 bit
            assert_eq!(out.data[pos + 7] >> 4, code, "{aspect:?}");
        }
    }

    #[test]
    fn b_frames_and_field_motion_roundtrip() {
        let codec = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        }
        .codec(DvdVideoCodec::Mpeg2, DvdAspect::FourThree);
        let p = mpeg2::EncodeParams::from(&b_field_params());
        let mut enc = mpeg2::Encoder::new(codec);
        let mut dec = mpeg2::Decoder::new(codec);
        let mut kinds = Vec::new();
        for i in 0..12 {
            let src = video_to_yuv(&scene(754, 480, i * 3), 754, codec);
            for e in enc.push(&src, &p) {
                kinds.push(e.kind);
                let d = dec.decode(&e.data, true).expect("decode");
                assert_eq!(
                    d.yuv, e.recon,
                    "{:?} temporal {} recon mismatch",
                    e.kind, e.temporal
                );
            }
        }
        assert!(kinds.contains(&mpeg2::PictureKind::B));
        assert!(kinds.contains(&mpeg2::PictureKind::P));
        assert!(kinds.contains(&mpeg2::PictureKind::I));
    }

    #[test]
    fn composite_uses_receiver_decoder_params() {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        let p = DvdVideoParams::default();
        let src = scene(754, 480, 0);
        let mut notch = DvdSim::new(f);
        let mut comb = DvdSim::new(f);
        comb.set_decoder_params(&rarvs_composite::params::DecoderParams {
            yc_separation: rarvs_composite::params::YcSeparation::Comb,
            ..Default::default()
        });
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..4u64 {
            let parity = (i & 1) as u8;
            a = notch
                .process(&src, parity, i / 2, &p, 7, DvdOutput::Composite)
                .data
                .clone();
            b = comb
                .process(&src, parity, i / 2, &p, 7, DvdOutput::Composite)
                .data
                .clone();
        }
        assert_ne!(a, b, "受像機の Y/C 分離設定が出力に反映されていない");
    }

    #[test]
    fn dvd_sim_b_frames_and_field_motion() {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        let mut sim = DvdSim::new(f);
        let p = b_field_params();
        let src = scene(754, 480, 2);
        let mut outputs = Vec::new();
        for i in 0..12u64 {
            outputs.push(
                sim.process(&src, (i & 1) as u8, i / 2, &p, 7, DvdOutput::Direct)
                    .data
                    .clone(),
            );
        }
        assert!(outputs.iter().any(|o| *o != outputs[0]));
        assert!(sim.stats().bits > 0);
        assert_eq!(sim.stats().decode_errors, 0);
    }

    #[test]
    fn mpeg1_dvd_runs() {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        let mut sim = DvdSim::new(f);
        let p = DvdVideoParams {
            video: DvdVideoCodec::Mpeg1,
            bitrate_kbps: 1856.0,
            b_frames: 2,
            gop_frames: 15,
            ..DvdVideoParams::default()
        };
        let src = scene(754, 480, 3);
        let mut outputs = Vec::new();
        for i in 0..10u64 {
            outputs.push(
                sim.process(&src, (i & 1) as u8, i / 2, &p, 9, DvdOutput::Direct)
                    .data
                    .clone(),
            );
        }
        assert_eq!(outputs[0].len(), 754 * 480 * 3);
        assert!(outputs.iter().any(|o| *o != outputs[0]));
        assert!(outputs[0].iter().any(|v| (*v - 0.5).abs() > 0.1));
        assert!(sim.stats().bits > 0);
        assert_eq!(sim.stats().decode_errors, 0);
    }

    /// 固定 Q モードは MPEG-1 / MPEG-2 の両方で、指定した Q をそのまま使う。
    #[test]
    fn fixed_q_applies_to_both_codecs() {
        let f = DvdFormat {
            active_width: 754,
            frame_lines: 480,
            field_rate: 59.94,
            pal: false,
        };
        for video in [DvdVideoCodec::Mpeg2, DvdVideoCodec::Mpeg1] {
            let mut sim = DvdSim::new(f);
            let p = DvdVideoParams {
                video,
                rate_mode: DvdRateMode::FixedQ,
                q: 9,
                bitrate_kbps: 200.0,
                b_frames: 2,
                gop_frames: 9,
                ..DvdVideoParams::default()
            };
            let src = scene(754, 480, 4);
            for i in 0..4u64 {
                sim.process(&src, (i & 1) as u8, i / 2, &p, 9, DvdOutput::Direct);
            }
            assert_eq!(sim.stats().q, 9, "{video:?}");
            assert_eq!(sim.stats().decode_errors, 0, "{video:?}");
        }
    }

    #[test]
    fn discard_errors_are_deterministic() {
        let p = DvdVideoParams {
            read_error_rate: 300.0,
            scratch_rate: 30.0,
            scratch_length: 64.0,
            ecc: false,
            ..DvdVideoParams::default()
        };
        let mut a = vec![0u8; 4096];
        let mut b = vec![0u8; 4096];
        for (i, v) in a.iter_mut().enumerate() {
            *v = i as u8;
        }
        a[0..4].copy_from_slice(&[0, 0, 1, 0x01]);
        a[100..104].copy_from_slice(&[0, 0, 1, 0x02]);
        let orig = a.clone();
        b.copy_from_slice(&a);
        let ea = disc::apply(&mut a, &p, &mut Rng::derive(1, 0, 0, 9), 30.0);
        let eb = disc::apply(&mut b, &p, &mut Rng::derive(1, 0, 0, 9), 30.0);
        assert_eq!(ea, eb);
        assert_eq!(a, b);
        assert_ne!(a, orig);
        assert!(ea > 0);
    }

    /// 低ビットの DAC は階調を粗くするだけで、値を増幅して白飛びさせてはいけない。
    #[test]
    fn low_dac_bits_quantizes_instead_of_saturating() {
        let (w, h) = (64usize, 32usize);
        let mut yuv = Yuv420::new(w, h);
        yuv.y.fill(100);
        yuv.cb.fill(128);
        yuv.cr.fill(128);
        let p = DvdVideoParams {
            dac_bits: 4,
            ..DvdVideoParams::default()
        };
        let mut out = VideoFrame::new(w, h);
        player::write(&yuv, &mut out, w, &p, DvdOutput::Component);
        // 4 bit DAC は Y=100 を 96 に丸める。無彩色の中輝度のままで、白 (1.0) にはならない
        let expect = (96.0 - 16.0) * 1.164 / 255.0;
        for px in out.data.chunks(3) {
            assert!((px[0] - expect).abs() < 1e-5, "r {} != {expect}", px[0]);
            assert_eq!(px[0], px[1]);
            assert_eq!(px[1], px[2]);
        }
    }
}
