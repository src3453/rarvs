//! VCR playback noise reduction in the recovered Y/C domain.
//!
//! - YNR: the HQ playback circuit of JVC VTG82063 Fig. 3-4-9. A 1H recursive
//!   low-pass runs on the *input*; the residual is scaled, limited and subtracted.
//! - 3D-DNR: the frame-recursive YNR/CNR block of the NEC uPD64083. Y and each
//!   colour difference go through their own limiter, which falls back to zero for
//!   large frame differences (motion), so no separate motion map is needed.
//!
//! Sources, measured values and assumptions: docs/vcr-noise-reduction.md

/// Feedback of the 1H loop. The guides give the topology but no value; 0.5 with full
/// residual gain is 4.8 dB on white noise (LA7386 guarantees at least 2.5 dB in LP/EP).
const YNR_K: f32 = 0.5;
/// Peak correction. AN3501NFBP: 110 mVp-p at an output where 100% white is 2.1 Vp-p (140 IRE).
const YNR_LIMIT_IRE: f32 = 3.7;
/// Lines differing by more than this are uncorrelated (LA7386, typ.).
const YNR_UNCORRELATED_IRE: f32 = 22.0;

/// Largest recursion coefficient of the uPD64083 (YNRK/CNRK = 1).
const DNR_K_MAX: f32 = 7.0 / 8.0;
/// Limit level relative to the level where the output returns to zero (3 of 8 LSB).
const DNR_LIMIT_RATIO: f32 = 3.0 / 8.0;

/// Full ADC range: 140 IRE = 820 of 1024 codes, pedestal at 256 (uPD64083, Y and C alike).
const ADC_RANGE_IRE: f32 = 1024.0 * 140.0 / 820.0;

#[derive(Clone, Copy)]
pub(crate) struct NrSettings {
    /// Gain of the YNR residual, 0..1
    pub ynr_strength: f32,
    /// Recursion of the DNR, 0..1 (1 = 7/8)
    pub dnr_strength: f32,
    /// Frame difference at which the DNR stops correcting [IRE]
    pub motion_threshold_ire: f32,
    /// ADC/DAC bits around the DNR (0 = no quantization)
    pub adc_dac_bits: u32,
    /// Size of 1 IRE in the U/V planes (they already carry the receiver's saturation)
    pub chroma_per_ire: f32,
}

/// The field with the same parity one frame (two fields) earlier, after NR.
#[derive(Default)]
struct FieldHistory {
    index: Option<u64>,
    y: Vec<f32>,
    u: Vec<f32>,
    v: Vec<f32>,
}

#[derive(Default)]
pub(crate) struct NoiseReduction {
    /// One slot per interlaced field parity; each is revisited once per frame.
    history: [FieldHistory; 2],
    /// 1H delay lines of the YNR: previous input and low-pass output
    line_input: Vec<f32>,
    line_lowpass: Vec<f32>,
}

impl NoiseReduction {
    pub(crate) fn reset(&mut self) {
        for history in &mut self.history {
            history.index = None;
        }
    }

    pub(crate) fn process(&mut self, field_index: u64, width: usize, y: &mut [f32], u: &mut [f32], v: &mut [f32], s: &NrSettings) {
        debug_assert!(y.len() == u.len() && y.len() == v.len());
        // The YNR is analog (CCD delay line), ahead of the converters of the digital block.
        self.ynr(y, width, s.ynr_strength.clamp(0.0, 1.0));

        let k = s.dnr_strength.clamp(0.0, 1.0) * DNR_K_MAX;
        if k <= 0.0 {
            self.reset();
            return;
        }
        let bits = s.adc_dac_bits.min(10);
        let adc = |plane: &mut [f32], unit: f32, pedestal: f32| {
            if bits > 0 {
                quantize(plane, bits, unit, pedestal);
            }
        };
        let threshold = s.motion_threshold_ire.max(0.1);
        let history = &mut self.history[(field_index & 1) as usize];
        // A seek or a skipped field breaks the frame delay: pass the field through once.
        let valid = field_index >= 2 && history.index == Some(field_index - 2) && history.y.len() == y.len();
        let planes = [
            (y, &mut history.y, 1.0, 0.25),
            (u, &mut history.u, s.chroma_per_ire, 0.5),
            (v, &mut history.v, s.chroma_per_ire, 0.5),
        ];
        for (plane, previous, unit, pedestal) in planes {
            adc(plane, unit, pedestal);
            if valid {
                let zero_at = threshold * unit;
                let limit = zero_at * DNR_LIMIT_RATIO;
                for (now, &before) in plane.iter_mut().zip(previous.iter()) {
                    *now -= noise_component(*now - before, k, limit, zero_at);
                }
                adc(plane, unit, pedestal);
            }
            previous.clear();
            previous.extend_from_slice(plane);
        }
        history.index = Some(field_index);
    }

    fn ynr(&mut self, y: &mut [f32], width: usize, gain: f32) {
        if gain <= 0.0 || width == 0 || y.len() < 2 * width {
            return;
        }
        let (first, rest) = y.split_at_mut(width);
        self.line_input.clear();
        self.line_input.extend_from_slice(first);
        self.line_lowpass.clear();
        self.line_lowpass.extend_from_slice(first);
        for line in rest.chunks_exact_mut(width) {
            for ((sample, before), lowpass) in line.iter_mut().zip(&mut self.line_input).zip(&mut self.line_lowpass) {
                let input = *sample;
                let correlated = (input - *before).abs() <= YNR_UNCORRELATED_IRE;
                // Without correlation the loop restarts from the current line.
                *lowpass = if correlated { input + YNR_K * (*lowpass - input) } else { input };
                *before = input;
                *sample = input - (gain * (input - *lowpass)).clamp(-YNR_LIMIT_IRE, YNR_LIMIT_IRE);
            }
        }
    }
}

/// Nonlinear filter of the uPD64083 (YNRK/YNRLIM/YNRINV): slope `k` for small
/// differences, flat at `limit`, then down with slope -1 to zero at `zero_at`.
#[inline]
fn noise_component(difference: f32, k: f32, limit: f32, zero_at: f32) -> f32 {
    let size = difference.abs();
    (k * size).min(limit).min((zero_at - size).max(0.0)).copysign(difference)
}

/// ADC/DAC with `1 << bits` codes; `unit` is the size of 1 IRE and `pedestal` the
/// position of zero in the range. Zero is always a code, so grey stays grey.
fn quantize(plane: &mut [f32], bits: u32, unit: f32, pedestal: f32) {
    let codes = (1u32 << bits) as f32;
    let step = ADC_RANGE_IRE / codes * unit;
    if step <= 0.0 {
        return;
    }
    let zero = (codes * pedestal).floor();
    let per_step = 1.0 / step;
    for sample in plane {
        // Codes are never negative, so truncation rounds (and unlike `round` it vectorizes)
        let code = (*sample * per_step + zero + 0.5).clamp(0.0, codes - 0.5) as i32;
        *sample = (code as f32 - zero) * step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 256;
    const H: usize = 240;
    const OFF: NrSettings =
        NrSettings { ynr_strength: 0.0, dnr_strength: 0.0, motion_threshold_ire: 5.5, adc_dac_bits: 0, chroma_per_ire: 0.01 };

    /// Reproducible Gaussian-like noise (sum of 12 uniforms)
    fn noise(seed: &mut u64, sigma: f32) -> f32 {
        let mut sum = -6.0;
        for _ in 0..12 {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            sum += (*seed >> 40) as f32 / (1u64 << 24) as f32;
        }
        sum * sigma
    }

    fn rms(v: &[f32], mean: f32) -> f32 {
        (v.iter().map(|x| (x - mean).powi(2) as f64).sum::<f64>() / v.len() as f64).sqrt() as f32
    }

    fn db(before: f32, after: f32) -> f32 {
        20.0 * (before / after).log10()
    }

    #[test]
    fn ynr_gain_covers_the_datasheet_figures() {
        // (strength, expected dB): the first two are the LA7386 minimum for SP and LP/EP
        for (strength, expected) in [(0.35, 1.6), (0.55, 2.6), (1.0, 4.8)] {
            let mut seed = 1;
            let mut y: Vec<f32> = (0..W * H).map(|_| 50.0 + noise(&mut seed, 0.7)).collect();
            let before = rms(&y[W * 8..], 50.0);
            NoiseReduction::default().ynr(&mut y, W, strength);
            let got = db(before, rms(&y[W * 8..], 50.0));
            assert!((got - expected).abs() < 0.2, "strength {strength}: {got} dB");
        }
    }

    #[test]
    fn ynr_keeps_uncorrelated_edges_and_limits_the_rest() {
        let step = |level: f32| {
            let mut y: Vec<f32> = (0..W * 20).map(|i| if i / W < 10 { 0.0 } else { level }).collect();
            NoiseReduction::default().ynr(&mut y, W, 1.0);
            y.iter().step_by(W).copied().collect::<Vec<_>>()
        };
        let strong = step(60.0);
        assert!(strong[..10].iter().all(|&v| v == 0.0) && strong[10..].iter().all(|&v| v == 60.0));
        let weak = step(20.0);
        assert!((weak[10] - (20.0 - YNR_LIMIT_IRE)).abs() < 1e-4);
        assert!((weak[19] - 20.0).abs() < 0.05);
    }

    #[test]
    fn dnr_curve_matches_the_register_table() {
        // YNRK = 1, YNRLIM = 3, YNRINV = 1, in 8-bit LSB
        let f = |d: f32| noise_component(d, 7.0 / 8.0, 3.0, 8.0);
        for (input, output) in [(0.0, 0.0), (2.0, 1.75), (4.0, 3.0), (5.0, 3.0), (7.0, 1.0), (8.0, 0.0), (40.0, 0.0)] {
            assert_eq!(f(input), output);
            assert_eq!(f(-input), -output);
        }
    }

    #[test]
    fn dnr_averages_still_noise() {
        let s = NrSettings { dnr_strength: 1.0, ..OFF };
        let (mut nr, mut seed) = (NoiseReduction::default(), 7);
        let mut out = Vec::new();
        for field in 0..80 {
            let mut plane = |sigma: f32| (0..W * H).map(|_| noise(&mut seed, sigma)).collect::<Vec<_>>();
            let (mut y, mut u, mut v) = (plane(0.5), plane(0.005), plane(0.005));
            nr.process(field, W, &mut y, &mut u, &mut v, &s);
            out = vec![db(0.5, rms(&y, 0.0)), db(0.005, rms(&u, 0.0)), db(0.005, rms(&v, 0.0))];
        }
        // Linear recursion with 7/8 gives 11.8 dB
        assert!(out.iter().all(|g| (10.5..12.3).contains(g)), "{out:?}");
    }

    #[test]
    fn dnr_leaves_no_trail_and_treats_colour_on_its_own() {
        let s = NrSettings { dnr_strength: 1.0, ..OFF };
        let mut nr = NoiseReduction::default();
        for field in 0..4 {
            nr.process(field, W, &mut vec![10.0; W], &mut vec![0.0; W], &mut vec![0.0; W], &s);
        }
        // Colour changes while luma stays: the new colour appears at once.
        let (mut y, mut u, mut v) = (vec![11.0; W], vec![0.3; W], vec![0.0; W]);
        nr.process(4, W, &mut y, &mut u, &mut v, &s);
        assert!(u.iter().all(|&x| x == 0.3));
        assert!((y[0] - 10.125).abs() < 1e-5);
        // A skipped field passes through.
        let mut y = vec![11.0; W];
        nr.process(8, W, &mut y, &mut vec![0.3; W], &mut vec![0.0; W], &s);
        assert!(y.iter().all(|&x| x == 11.0));
    }

    #[test]
    fn converters_keep_black_and_grey() {
        for bits in 1..=10 {
            let mut plane = vec![0.0, 1e-5, -1e-5];
            quantize(&mut plane, bits, 0.01, 0.5);
            assert!(plane.iter().all(|&x| x == 0.0), "{bits} bits: {plane:?}");
        }
        let mut y = vec![-40.0, 100.0, 200.0];
        quantize(&mut y, 8, 1.0, 0.25);
        assert!((y[0] + 40.0).abs() < 0.35 && (y[1] - 100.0).abs() < 0.35 && (y[2] - 130.4).abs() < 0.5);
    }
}
