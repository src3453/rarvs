//! Plane conversions for video files: decoder output into the session's input,
//! and the processed picture into encoder input.

use crate::session::Plane;

/// Copy `plane` with limited-range samples (luma 16..235, chroma 16..240)
/// expanded to the full range [`crate::session::Session`] expects.
pub fn expand_range(plane: &[u8], chroma: bool, out: &mut Vec<u8>) {
    let lut: [u8; 256] = std::array::from_fn(|i| {
        let v = i as f32;
        let full = if chroma { (v - 128.0) * 255.0 / 224.0 + 128.0 } else { (v - 16.0) * 255.0 / 219.0 };
        full.round().clamp(0.0, 255.0) as u8
    });
    out.clear();
    out.extend(plane.iter().map(|&v| lut[v as usize]));
}

/// A writable plane of a `YUV_420_888` image.
pub struct PlaneMut<'a> {
    pub data: &'a mut [u8],
    pub row_stride: usize,
    pub pixel_stride: usize,
}

impl PlaneMut<'_> {
    fn covers(&self, width: usize, height: usize) -> bool {
        Plane { data: self.data, row_stride: self.row_stride, pixel_stride: self.pixel_stride }
            .covers(width, height)
    }

    fn set(&mut self, x: usize, y: usize, value: f32) {
        self.data[y * self.row_stride + x * self.pixel_stride] = (value + 0.5) as u8;
    }
}

/// Scale an RGBA8 picture to `width` x `height` (bilinear) and write it as
/// limited-range BT.601 4:2:0, which is what H.264 encoders expect.
/// `width` and `height` must be even.
pub fn rgba_to_yuv420(
    rgba: &[u8],
    (src_w, src_h): (usize, usize),
    planes: &mut [PlaneMut; 3],
    (width, height): (usize, usize),
) -> Result<(), &'static str> {
    if src_w == 0 || src_h == 0 || rgba.len() < src_w * src_h * 4 {
        return Err("picture is smaller than stated");
    }
    let [y, u, v] = planes;
    if width % 2 != 0
        || height % 2 != 0
        || !y.covers(width, height)
        || !u.covers(width / 2, height / 2)
        || !v.covers(width / 2, height / 2)
    {
        return Err("encoder planes do not fit the picture");
    }
    // Source index pair and weight for each destination coordinate.
    let axis = |dst: usize, src: usize| -> Vec<(usize, usize, f32)> {
        (0..dst)
            .map(|i| {
                let p = ((i as f32 + 0.5) * src as f32 / dst as f32 - 0.5).clamp(0.0, (src - 1) as f32);
                (p as usize, (p as usize + 1).min(src - 1), p.fract())
            })
            .collect()
    };
    let (xs, ys) = (axis(width, src_w), axis(height, src_h));
    let sample = |x: usize, row: usize| -> [f32; 3] {
        let (x0, x1, fx) = xs[x];
        let (y0, y1, fy) = ys[row];
        std::array::from_fn(|c| {
            let at = |x: usize, y: usize| rgba[(y * src_w + x) * 4 + c] as f32;
            let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
            let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
            top + (bottom - top) * fy
        })
    };
    for row in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let mut sum = [0.0f32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let [r, g, b] = sample(x + dx, row + dy);
                y.set(x + dx, row + dy, 16.0 + 0.2568 * r + 0.5041 * g + 0.0979 * b);
                sum = [sum[0] + r, sum[1] + g, sum[2] + b];
            }
            let [r, g, b] = sum.map(|s| s * 0.25);
            u.set(x / 2, row / 2, 128.0 - 0.1482 * r - 0.2910 * g + 0.4392 * b);
            v.set(x / 2, row / 2, 128.0 + 0.4392 * r - 0.3678 * g - 0.0714 * b);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_limited_range() {
        let mut out = Vec::new();
        expand_range(&[16, 235, 0, 255], false, &mut out);
        assert_eq!(out, [0, 255, 0, 255]);
        expand_range(&[16, 128, 240], true, &mut out);
        assert_eq!(out, [1, 128, 255]);
    }

    #[test]
    fn white_scales_to_limited_white() {
        let rgba = vec![255u8; 8 * 8 * 4];
        let (mut y, mut u, mut v) = (vec![0u8; 16], vec![0u8; 4], vec![0u8; 4]);
        fn plane(data: &mut [u8], row_stride: usize) -> PlaneMut<'_> {
            PlaneMut { data, row_stride, pixel_stride: 1 }
        }
        let mut planes = [plane(&mut y, 4), plane(&mut u, 2), plane(&mut v, 2)];
        rgba_to_yuv420(&rgba, (8, 8), &mut planes, (4, 4)).unwrap();
        assert!(y.iter().all(|&v| v == 235));
        assert!(u.iter().chain(&v).all(|&v| v == 128));
        let mut planes = [plane(&mut y[..2], 4), plane(&mut u, 2), plane(&mut v, 2)];
        assert!(rgba_to_yuv420(&rgba, (8, 8), &mut planes, (4, 4)).is_err());
    }
}
