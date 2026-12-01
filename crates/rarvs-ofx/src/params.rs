//! Map OpenFX parameter values onto `rarvs_ntsc::Params`.
//!
//! The knobs are the same four tape macros as the app's simple mode
//! (`src/lib/simple.ts`) plus the tape format/standard table from
//! (`src/lib/params.ts`). Keep the numbers in sync with those files.

use rarvs_ntsc::params::{Connection, LumaModel, MagneticMedia, Params, TapeFormat, TvStandard};

/// Which transfer function the host's float image uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// Display-referred (sRGB / Rec.709 gamma). DaVinci Resolve timelimes.
    Display,
    /// Scene-linear float. Natron, Blender, EXR sequences.
    Linear,
}

impl Transfer {
    pub fn from_index(index: i32) -> Self {
        if index == 1 {
            Self::Linear
        } else {
            Self::Display
        }
    }
}

/// One OpenFX parameter snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    pub standard_index: i32,
    pub format_index: i32,
    /// 0..100, as shown in the host UI.
    pub wear: f64,
    pub noise: f64,
    pub shake: f64,
    pub fade: f64,
    pub seed: i32,
    pub transfer_index: i32,
    /// JSON object merged over the built parameters; empty means no overrides.
    pub overrides: String,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            standard_index: 0,
            format_index: 0,
            wear: 0.0,
            noise: 0.0,
            shake: 0.0,
            fade: 0.0,
            seed: 0,
            transfer_index: 0,
            overrides: String::new(),
        }
    }
}

impl Values {
    pub fn transfer(&self) -> Transfer {
        Transfer::from_index(self.transfer_index)
    }
}

pub fn standard(index: i32) -> TvStandard {
    if index == 1 {
        TvStandard::Pal
    } else {
        TvStandard::Ntsc
    }
}

pub fn format(index: i32) -> TapeFormat {
    match index {
        1 => TapeFormat::Svhs,
        2 => TapeFormat::Beta,
        3 => TapeFormat::SuperBeta,
        4 => TapeFormat::Video8,
        5 => TapeFormat::Hi8,
        6 => TapeFormat::Dv,
        7 => TapeFormat::Digital8,
        _ => TapeFormat::Vhs,
    }
}

struct FormatSpec {
    fm_ntsc: [f32; 2],
    fm_pal: [f32; 2],
    color_under_ntsc: f32,
    color_under_pal: f32,
    luma_bw_mhz: f32,
    channel_mhz: f32,
    speed_ntsc: f32,
    speed_pal: f32,
    media: MagneticMedia,
    noise: f32,
    connection: Connection,
    dropout_rate: f32,
}

fn format_spec(format: TapeFormat) -> Option<FormatSpec> {
    let spec = match format {
        TapeFormat::Vhs => FormatSpec {
            fm_ntsc: [3.4, 4.4],
            fm_pal: [3.8, 4.8],
            color_under_ntsc: 629.0,
            color_under_pal: 627.0,
            luma_bw_mhz: 3.0,
            channel_mhz: 5.5,
            speed_ntsc: 5.8,
            speed_pal: 4.85,
            media: MagneticMedia::Cobalt,
            noise: 0.05,
            connection: Connection::Composite,
            dropout_rate: 0.002,
        },
        TapeFormat::Svhs => FormatSpec {
            fm_ntsc: [5.4, 7.0],
            fm_pal: [5.4, 7.0],
            color_under_ntsc: 629.0,
            color_under_pal: 627.0,
            luma_bw_mhz: 5.0,
            channel_mhz: 8.5,
            speed_ntsc: 5.8,
            speed_pal: 4.85,
            media: MagneticMedia::HighCobalt,
            noise: 0.04,
            connection: Connection::SVideo,
            dropout_rate: 0.002,
        },
        TapeFormat::Beta => FormatSpec {
            fm_ntsc: [3.6, 4.8],
            fm_pal: [3.8, 5.2],
            color_under_ntsc: 688.0,
            color_under_pal: 685.0,
            luma_bw_mhz: 3.2,
            channel_mhz: 6.0,
            speed_ntsc: 6.9,
            speed_pal: 5.83,
            media: MagneticMedia::Cobalt,
            noise: 0.05,
            connection: Connection::Composite,
            dropout_rate: 0.002,
        },
        TapeFormat::SuperBeta => FormatSpec {
            fm_ntsc: [4.4, 5.6],
            fm_pal: [4.4, 5.6],
            color_under_ntsc: 688.0,
            color_under_pal: 685.0,
            luma_bw_mhz: 3.8,
            channel_mhz: 7.0,
            speed_ntsc: 6.9,
            speed_pal: 5.83,
            media: MagneticMedia::Cobalt,
            noise: 0.045,
            connection: Connection::Composite,
            dropout_rate: 0.002,
        },
        TapeFormat::Video8 => FormatSpec {
            fm_ntsc: [4.2, 5.4],
            fm_pal: [4.2, 5.4],
            color_under_ntsc: 743.0,
            color_under_pal: 732.0,
            luma_bw_mhz: 3.0,
            channel_mhz: 6.5,
            speed_ntsc: 3.75,
            speed_pal: 3.12,
            media: MagneticMedia::MetalParticle,
            noise: 0.05,
            connection: Connection::Composite,
            // Thin evaporated tape drops out more often.
            dropout_rate: 0.004,
        },
        TapeFormat::Hi8 => FormatSpec {
            fm_ntsc: [5.7, 7.7],
            fm_pal: [5.7, 7.7],
            color_under_ntsc: 743.0,
            color_under_pal: 732.0,
            luma_bw_mhz: 4.8,
            channel_mhz: 9.5,
            speed_ntsc: 3.75,
            speed_pal: 3.12,
            media: MagneticMedia::MetalParticle,
            noise: 0.04,
            connection: Connection::SVideo,
            dropout_rate: 0.004,
        },
        TapeFormat::Custom | TapeFormat::Dv | TapeFormat::Digital8 => return None,
    };
    Some(spec)
}

#[inline]
fn clamp01(value: f64) -> f32 {
    value.clamp(0.0, 1.0) as f32
}

/// Apply the standard-dependent and format-dependent defaults, mirroring
/// `retarget()` in `src/lib/params.ts`.
fn retarget(params: &mut Params, tv: TvStandard, format: TapeFormat) {
    params.standard = tv;
    params.encoder.luma_bw_mhz = if tv == TvStandard::Pal { 5.0 } else { 4.2 };
    if tv == TvStandard::Pal {
        params.audio.hum_hz = 50.0;
    }

    params.tape.format = format;
    if format.is_digital() {
        params.output.connection = Connection::SVideo;
        match format {
            TapeFormat::Dv => {
                params.dv.burst_rate = 0.0;
                params.dv.noise_rate = 0.0;
            }
            TapeFormat::Digital8 => {
                params.dv.burst_rate = 0.3;
                params.dv.noise_rate = 0.5;
            }
            _ => {}
        }
        return;
    }
    let Some(spec) = format_spec(format) else {
        return;
    };
    let pal = tv == TvStandard::Pal;
    params.tape.luma_model = LumaModel::Fm;
    params.tape.fm_sync_mhz = if pal { spec.fm_pal[0] } else { spec.fm_ntsc[0] };
    params.tape.fm_white_mhz = if pal { spec.fm_pal[1] } else { spec.fm_ntsc[1] };
    params.tape.color_under_khz = if pal {
        spec.color_under_pal
    } else {
        spec.color_under_ntsc
    };
    params.tape.writing_speed_mps = if pal { spec.speed_pal } else { spec.speed_ntsc };
    params.tape.fm_channel_mhz = spec.channel_mhz;
    params.tape.fm_noise = spec.noise;
    params.tape.luma_bw_mhz = spec.luma_bw_mhz;
    params.tape.magnetic_media = spec.media;
    params.tape.dropout_rate = spec.dropout_rate;
    params.output.connection = spec.connection;
}

/// Apply one of the simple-mode macros, mirroring `applyMacro()` in
/// `src/lib/simple.ts`. `base` is the retargeted default snapshot.
fn apply_macro(params: &mut Params, base: &Params, macro_name: &str, value: f64) {
    let v = clamp01(value / 100.0);
    let v2 = v * v;
    match macro_name {
        "wear" => {
            params.tape.luma_bw_mhz = base.tape.luma_bw_mhz * (1.0 - 0.45 * v);
            params.tape.chroma_bw_khz = base.tape.chroma_bw_khz * (1.0 - 0.5 * v);
            params.tape.fm_channel_mhz = base.tape.fm_channel_mhz * (1.0 - 0.3 * v);
            params.tape.dropout_rate = base.tape.dropout_rate + 0.03 * v2;
            params.tape.dropout_length = base.tape.dropout_length + 60.0 * v;
            params.tape.crease_rate = base.tape.crease_rate + 2.0 * v2;
            params.tape.head_clog_rate = base.tape.head_clog_rate + 0.5 * v2;
        }
        "noise" => {
            params.tape.luma_noise_ire = base.tape.luma_noise_ire + 8.0 * v;
            params.tape.fm_noise = base.tape.fm_noise + 0.15 * v;
            params.tape.chroma_noise_ire = base.tape.chroma_noise_ire + 4.0 * v;
            params.tape.chroma_phase_noise_deg = base.tape.chroma_phase_noise_deg + 9.0 * v;
            params.signal.vertical_sync.noise_ire = base.signal.vertical_sync.noise_ire + 6.0 * v;
            params.signal.horizontal_sync.noise_ire =
                base.signal.horizontal_sync.noise_ire + 6.0 * v;
            params.signal.color_burst.noise_ire = base.signal.color_burst.noise_ire + 4.0 * v;
            params.signal.chroma_subcarrier.noise_ire =
                base.signal.chroma_subcarrier.noise_ire + 6.0 * v;
        }
        "shake" => {
            params.transport.jitter_samples = base.transport.jitter_samples + 2.6 * v;
            params.transport.wow_samples = base.transport.wow_samples + 3.0 * v;
            params.transport.vertical_jitter = base.transport.vertical_jitter + 0.8 * v;
            params.transport.head_switch_offset = base.transport.head_switch_offset + 14.0 * v;
            params.transport.tracking_error = base.transport.tracking_error + 0.45 * v;
            params.transport.skew_samples = base.transport.skew_samples + 12.0 * v;
        }
        "fade" => {
            params.encoder.chroma_gain = base.encoder.chroma_gain * (1.0 - 0.4 * v);
            params.tape.color_under_level = base.tape.color_under_level * (1.0 - 0.7 * v);
            params.decoder.saturation = base.decoder.saturation * (1.0 - 0.25 * v);
            // Only the tanh magnetic model uses this value.
            params.tape.saturation_ire = base.tape.saturation_ire - 35.0 * v;
        }
        _ => {}
    }
}

fn merge(base: &mut serde_json::Value, overrides: serde_json::Value) {
    match (base, overrides) {
        (serde_json::Value::Object(base), serde_json::Value::Object(overrides)) => {
            for (key, value) in overrides {
                match base.get_mut(&key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

/// Build the full simulation parameter set from one OFX snapshot.
///
/// Returns an error when the advanced JSON override cannot be parsed or does
/// not match the `Params` schema; callers should report it and keep the last
/// good parameters.
pub fn build(values: &Values) -> Result<Params, String> {
    let tv = standard(values.standard_index);
    let format = format(values.format_index);
    let mut params = Params::default();
    retarget(&mut params, tv, format);
    let base = params.clone();
    apply_macro(&mut params, &base, "wear", values.wear);
    apply_macro(&mut params, &base, "noise", values.noise);
    apply_macro(&mut params, &base, "shake", values.shake);
    apply_macro(&mut params, &base, "fade", values.fade);
    params.seed = values.seed.max(0) as u64;

    let overrides = values.overrides.trim();
    if !overrides.is_empty() {
        let parsed: serde_json::Value = serde_json::from_str(overrides)
            .map_err(|error| format!("advanced JSON is not valid: {error}"))?;
        if !parsed.is_object() {
            return Err("advanced JSON must be an object".to_string());
        }
        let mut merged = serde_json::to_value(&params)
            .map_err(|error| format!("failed to serialize base parameters: {error}"))?;
        merge(&mut merged, parsed);
        params = serde_json::from_value(merged).map_err(|error| {
            format!("advanced JSON does not match the parameter schema: {error}")
        })?;
    }
    Ok(params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_vhs_ntsc() {
        let params = build(&Values::default()).unwrap();
        assert_eq!(params.standard, TvStandard::Ntsc);
        assert_eq!(params.tape.format, TapeFormat::Vhs);
        assert_eq!(params.tape.luma_model, LumaModel::Fm);
        assert_eq!(params.output.connection, Connection::Composite);
        assert_eq!(params.tape.fm_sync_mhz, 3.4);
        assert_eq!(params.tape.fm_white_mhz, 4.4);
        assert_eq!(params.seed, 0);
    }

    #[test]
    fn pal_retargets_tape_values() {
        let mut values = Values::default();
        values.standard_index = 1;
        let params = build(&values).unwrap();
        assert_eq!(params.standard, TvStandard::Pal);
        assert_eq!(params.tape.fm_sync_mhz, 3.8);
        assert_eq!(params.tape.fm_white_mhz, 4.8);
        assert_eq!(params.tape.writing_speed_mps, 4.85);
        assert_eq!(params.audio.hum_hz, 50.0);
    }

    #[test]
    fn svhs_uses_s_video_and_high_cobalt() {
        let mut values = Values::default();
        values.format_index = 1;
        let params = build(&values).unwrap();
        assert_eq!(params.tape.format, TapeFormat::Svhs);
        assert_eq!(params.tape.luma_bw_mhz, 5.0);
        assert_eq!(params.output.connection, Connection::SVideo);
        assert_eq!(params.tape.magnetic_media, MagneticMedia::HighCobalt);
    }

    #[test]
    fn digital_formats_do_not_use_analog_fm_defaults() {
        let mut values = Values::default();
        values.format_index = 7;
        let params = build(&values).unwrap();
        assert_eq!(params.tape.format, TapeFormat::Digital8);
        assert_eq!(params.output.connection, Connection::SVideo);
        assert_eq!(params.dv.burst_rate, 0.3);
        assert_eq!(params.dv.noise_rate, 0.5);
    }

    #[test]
    fn wear_reduces_bandwidth_and_adds_dropouts() {
        let mut values = Values::default();
        values.wear = 100.0;
        let params = build(&values).unwrap();
        assert!((params.tape.luma_bw_mhz - 3.0 * 0.55).abs() < 1e-6);
        assert!(params.tape.dropout_rate > 0.03);
        assert!(params.tape.crease_rate > 0.0);
    }

    #[test]
    fn overrides_merge_recursively() {
        let mut values = Values::default();
        values.overrides =
            r#"{"tape":{"luma_bw_mhz":1.5},"output":{"deinterlace":"bob"}}"#.to_string();
        let params = build(&values).unwrap();
        assert_eq!(params.tape.luma_bw_mhz, 1.5);
        assert_eq!(params.tape.fm_sync_mhz, 3.4);
        assert_eq!(
            params.output.deinterlace,
            rarvs_ntsc::params::Deinterlace::Bob
        );
    }

    #[test]
    fn invalid_override_is_an_error() {
        let mut values = Values::default();
        values.overrides = "{".to_string();
        assert!(build(&values).is_err());
        values.overrides = "[]".to_string();
        assert!(build(&values).is_err());
        values.overrides = r#"{"tape":{"luma_bw_mhz":"fast"}}"#.to_string();
        assert!(build(&values).is_err());
    }
}
