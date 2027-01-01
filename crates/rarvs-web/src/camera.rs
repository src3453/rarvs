//! カメラの絵を画面に置く。拡大・縮小はブラウザの canvas に任せ、切り取りと余白の帯だけをここで作る。
//! 置き方はデスクトップ版の ffmpeg のフィルタ (`scale_filter`) と同じ。

use crate::format::VideoFormat;
use rarvs_core::aspect::Backdrop;
use rarvs_ntsc::RgbFrame;
use rarvs_ntsc::params::{BarFill, SourceFit, SourceParams};

/// 表示の縦横比が `dar` の絵を置く大きさ [画素]。画面の画素は正方とは限らない
pub fn placed_size((w, h): (usize, usize), p: &SourceParams, fmt: &VideoFormat) -> (usize, usize) {
    let (fw, fh) = fmt.size;
    let dar = w.max(1) as f64 / h.max(1) as f64;
    // 絵を画面の高さに合わせたときの幅と、画面の幅に合わせたときの高さ
    let pixel = fmt.aspect.0 as f64 * fh as f64 / (fmt.aspect.1 as f64 * fw as f64);
    let wide = (fh as f64 * dar / pixel).round() as usize;
    let tall = (fw as f64 * pixel / dar).round() as usize;
    match p.fit {
        SourceFit::Stretch => (fw, fh),
        SourceFit::Contain if wide <= fw => (wide.max(1), fh),
        SourceFit::Contain => (fw, tall.clamp(1, fh)),
        SourceFit::Cover => (wide.max(fw), tall.max(fh)),
        SourceFit::Original => (w, h),
    }
}

/// `size` 画素の RGBA の絵を画面の中央に置き、はみ出す部分を切り、余白を帯で塗る
pub fn place(rgba: &[u8], (w, h): (usize, usize), p: &SourceParams, fmt: &VideoFormat, out: &mut RgbFrame) {
    let (fw, fh) = fmt.size;
    if (out.width, out.height) != (fw, fh) {
        *out = RgbFrame::new(fw, fh);
    }
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    if w < fw || h < fh {
        fill_bars(rgba, (w, h), p, fmt, out);
    }
    let (cw, ch) = (w.min(fw), h.min(fh));
    let (sx, sy) = ((w - cw) / 2, (h - ch) / 2);
    let (dx, dy) = ((fw - cw) / 2, (fh - ch) / 2);
    for y in 0..ch {
        let src = &rgba[((sy + y) * w + sx) * 4..][..cw * 4];
        let dst = &mut out.data[((dy + y) * fw + dx) * 3..][..cw * 3];
        for (d, s) in dst.chunks_exact_mut(3).zip(src.chunks_exact(4)) {
            d.copy_from_slice(&s[..3]);
        }
    }
}

fn fill_bars(rgba: &[u8], (w, h): (usize, usize), p: &SourceParams, fmt: &VideoFormat, out: &mut RgbFrame) {
    let (fw, fh) = fmt.size;
    let bars = &p.bars;
    if bars.fill == BarFill::Color {
        out.data.chunks_exact_mut(3).for_each(|d| d.copy_from_slice(&bars.color.0));
        return;
    }
    let screen = fmt.aspect.0 as f32 / fmt.aspect.1 as f32;
    // 元の画素のまま置いた絵は正方画素、ほかは画面の画素に直してある
    let picture = if p.fit == SourceFit::Original {
        w as f32 / h as f32
    } else {
        screen * (w as f32 / fw as f32) / (h as f32 / fh as f32)
    };
    let back = Backdrop::new((w, h), picture, screen, bars.sigma(), bars.tone(bars.gain()), |x, y| {
        let i = (y * w + x) * 4;
        std::array::from_fn(|c| rgba[i + c] as f32)
    });
    for (i, d) in out.data.chunks_exact_mut(3).enumerate() {
        let c = back.sample(((i % fw) as f32 + 0.5) / fw as f32, ((i / fw) as f32 + 0.5) / fh as f32);
        d.copy_from_slice(&c.map(|v| (v + 0.5) as u8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::NTSC;

    fn fmt() -> VideoFormat {
        VideoFormat::of(&NTSC)
    }

    /// 16:9 の絵は、収めると上下に、覆うと左右に余りが出る
    #[test]
    fn sixteen_nine_on_four_three() {
        let (fw, fh) = fmt().size;
        let size = |fit: SourceFit| placed_size((1280, 720), &fit.into(), &fmt());
        assert_eq!(size(SourceFit::Stretch), (fw, fh));
        assert_eq!(size(SourceFit::Contain), (fw, fh * 3 / 4));
        let (w, h) = size(SourceFit::Cover);
        assert!(h == fh && w.abs_diff(fw * 4 / 3) <= 1, "{w}x{h}");
        assert_eq!(size(SourceFit::Original), (1280, 720));
    }

    #[test]
    fn bars_surround_the_centered_picture() {
        let mut p = SourceParams::from(SourceFit::Contain);
        p.bars.color.0 = [10, 20, 30];
        let (w, h) = placed_size((1280, 720), &p, &fmt());
        let mut out = RgbFrame::new(0, 0);
        place(&vec![200; w * h * 4], (w, h), &p, &fmt(), &mut out);
        let at = |y: usize| out.data[(y * out.width + 300) * 3..][..3].to_vec();
        assert_eq!((at(5), at(240), at(475)), (vec![10, 20, 30], vec![200; 3], vec![10, 20, 30]));

        p.bars.fill = BarFill::Blur;
        place(&vec![200; w * h * 4], (w, h), &p, &fmt(), &mut out);
        let edge = out.data[(5 * out.width + 300) * 3];
        assert!((118..=122).contains(&edge), "{edge}");
    }

    /// 画面より大きい絵は中央を切り取る
    #[test]
    fn large_picture_is_cropped() {
        let p = SourceParams::from(SourceFit::Original);
        let (fw, fh) = fmt().size;
        let (w, h) = (fw + 100, fh + 20);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [((i % w) / 10) as u8, (i / w / 10) as u8, 0, 255]).collect();
        let mut out = RgbFrame::new(0, 0);
        place(&rgba, (w, h), &p, &fmt(), &mut out);
        assert_eq!(out.data[..3], [5, 1, 0]);
    }
}
