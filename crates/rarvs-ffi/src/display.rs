//! Host-boundary helpers for display-referred RGBA frames.
//!
//! The processor itself works in scene-linear light. OpenFX hosts such as
//! DaVinci Resolve deliver display-referred frames, and the plug-in resizes
//! them to the simulation grid before the transfer, so the expensive `powf`
//! runs on the ~754x480 grid instead of the full host frame.

use rayon::prelude::*;

/// Convert RGB from display gamma 2.2 to scene-linear. Alpha is untouched.
pub fn display_to_linear(pixels: &mut [f32]) {
    pixels.par_chunks_exact_mut(4).for_each(|pixel| {
        for channel in &mut pixel[..3] {
            *channel = channel.max(0.0).powf(2.2);
        }
    });
}

/// Convert RGB from scene-linear to display gamma 2.2. Alpha is untouched.
pub fn linear_to_display(pixels: &mut [f32]) {
    pixels.par_chunks_exact_mut(4).for_each(|pixel| {
        for channel in &mut pixel[..3] {
            *channel = channel.max(0.0).powf(1.0 / 2.2);
        }
    });
}

/// Convert RGB between premultiplied and straight alpha. Alpha is untouched.
pub fn transfer_premultiplication(
    pixels: &mut [f32],
    from_premultiplied: bool,
    to_premultiplied: bool,
) {
    if from_premultiplied == to_premultiplied {
        return;
    }
    pixels.par_chunks_exact_mut(4).for_each(|pixel| {
        let alpha = pixel[3].clamp(0.0, 1.0);
        for channel in &mut pixel[..3] {
            if to_premultiplied {
                *channel *= alpha;
            } else if alpha > 1e-8 {
                *channel /= alpha;
            } else {
                *channel = 0.0;
            }
        }
    });
}

/// Resize RGBA with a separable triangle filter. Downscaling widens the filter
/// to an area average, matching `LinearFrame::resized` in `rarvs-core`.
///
/// `src` and `dst` must contain `width * height * 4` floats. `dst` is fully
/// overwritten; its previous contents do not matter.
pub fn resize_rgba_area(
    src: &[f32],
    src_width: usize,
    src_height: usize,
    dst: &mut [f32],
    dst_width: usize,
    dst_height: usize,
) {
    assert!(src_width > 0 && src_height > 0 && dst_width > 0 && dst_height > 0);
    assert_eq!(src.len(), src_width * src_height * 4, "source size");
    assert_eq!(dst.len(), dst_width * dst_height * 4, "destination size");
    if src_width == dst_width && src_height == dst_height {
        dst.copy_from_slice(src);
        return;
    }

    let horizontal = resample_weights(src_width, dst_width);
    let vertical = resample_weights(src_height, dst_height);
    let mut mid = vec![0.0f32; dst_width * src_height * 4];

    mid.par_chunks_mut(dst_width * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let source = &src[y * src_width * 4..(y + 1) * src_width * 4];
            for (x, (start, weights)) in horizontal.iter().enumerate() {
                let mut acc = [0.0f32; 4];
                for (j, weight) in weights.iter().enumerate() {
                    let pixel = &source[(*start + j) * 4..(*start + j + 1) * 4];
                    for channel in 0..4 {
                        acc[channel] += sanitize(pixel[channel]) * weight;
                    }
                }
                row[x * 4..x * 4 + 4].copy_from_slice(&acc);
            }
        });

    dst.par_chunks_mut(dst_width * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let (start, weights) = &vertical[y];
            for (j, weight) in weights.iter().enumerate() {
                let source = &mid[(*start + j) * dst_width * 4..(*start + j + 1) * dst_width * 4];
                if j == 0 {
                    for (out, sample) in row.iter_mut().zip(source) {
                        *out = sample * weight;
                    }
                } else {
                    for (out, sample) in row.iter_mut().zip(source) {
                        *out += sample * weight;
                    }
                }
            }
        });
}

#[inline]
fn sanitize(value: f32) -> f32 {
    if value > 0.0 { value } else { 0.0 }
}

/// Output pixel → (first input pixel, normalized weights). The weights form a
/// triangle whose width grows with the downscale factor.
fn resample_weights(src: usize, dst: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = src as f32 / dst as f32;
    let support = scale.max(1.0);
    (0..dst)
        .map(|i| {
            let center = (i as f32 + 0.5) * scale;
            let lo = ((center - support).floor().max(0.0)) as usize;
            let hi = ((center + support).ceil() as usize).min(src);
            let mut weights: Vec<f32> = (lo..hi)
                .map(|j| (1.0 - ((j as f32 + 0.5 - center) / support).abs()).max(0.0))
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum > 0.0 {
                for weight in &mut weights {
                    *weight /= sum;
                }
                (lo, weights)
            } else {
                // Degenerate footprint: use the nearest pixel.
                let j = (center as usize).min(src - 1);
                (j, vec![1.0])
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_averages_the_four_pixels() {
        let mut src = vec![0.0f32; 2 * 2 * 4];
        for (i, pixel) in src.chunks_exact_mut(4).enumerate() {
            pixel[0] = i as f32;
            pixel[3] = 1.0;
        }
        let mut dst = vec![0.0f32; 4];
        resize_rgba_area(&src, 2, 2, &mut dst, 1, 1);
        // Area filter over 2x2: equal weights, so the mean is 1.5.
        assert!((dst[0] - 1.5).abs() < 1e-6, "{dst:?}");
        assert!((dst[3] - 1.0).abs() < 1e-6, "{dst:?}");
    }

    #[test]
    fn upscale_preserves_a_flat_color() {
        let src = [0.25f32, 0.5, 0.75, 1.0];
        let mut dst = vec![0.0f32; 2 * 2 * 4];
        resize_rgba_area(&src, 1, 1, &mut dst, 2, 2);
        for pixel in dst.chunks_exact(4) {
            for channel in 0..4 {
                assert!((pixel[channel] - src[channel]).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn premultiplication_round_trips() {
        let mut pixels = [0.5f32, 0.25, 0.125, 0.5];
        transfer_premultiplication(&mut pixels, true, false);
        assert!((pixels[0] - 1.0).abs() < 1e-6, "{pixels:?}");
        transfer_premultiplication(&mut pixels, false, true);
        assert!((pixels[0] - 0.5).abs() < 1e-6, "{pixels:?}");
        assert!((pixels[3] - 0.5).abs() < 1e-6, "{pixels:?}");
    }

    #[test]
    fn display_transfer_round_trips_rgb() {
        let mut pixels = [0.5f32, 0.25, 0.75, 0.3];
        display_to_linear(&mut pixels);
        linear_to_display(&mut pixels);
        for channel in 0..3 {
            assert!((pixels[channel] - [0.5, 0.25, 0.75][channel]).abs() < 1e-6);
        }
        assert!((pixels[3] - 0.3).abs() < 1e-6);
    }
}
