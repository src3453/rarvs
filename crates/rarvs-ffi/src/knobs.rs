//! Host knobs (TV standard, tape format, four damage macros) mapped onto
//! `rarvs_ntsc::Params`. Shared by the OpenFX plug-in and the Blender add-on.
//!
//! The knobs are the same four tape macros as the app's simple mode
//! (`src/lib/simple.ts`) plus the tape format/standard table from
//! (`src/lib/params.ts`). Keep the numbers in sync with those files.

use rarvs_ntsc::params::{Connection, LumaModel, MagneticMedia, Params, TapeFormat, TvStandard};

/// One snapshot of the host knobs.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Knobs {
    /// 0 = NTSC, 1 = PAL.
    pub standard_index: i32,
    /// VHS, S-VHS, Beta, Super Beta, Video8, Hi8, DV, Digital8, Betacam, Betacam SP,
    /// U-matic, U-matic SP, 1-inch Type C, Hi8 XR, VHS-C, S-VHS-C.
    pub format_index: i32,
    /// 0..100, as shown in the host UI.
    pub wear: f64,
    pub noise: f64,
    pub shake: f64,
    pub fade: f64,
    pub seed: i32,
    /// JSON object merged over the built parameters; empty means no overrides.
    pub overrides: String,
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
        8 => TapeFormat::Betacam,
        9 => TapeFormat::BetacamSp,
        10 => TapeFormat::Umatic,
        11 => TapeFormat::UmaticSp,
        12 => TapeFormat::TypeC,
        13 => TapeFormat::Hi8Xr,
        14 => TapeFormat::VhsC,
        15 => TapeFormat::SvhsC,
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
    dropout_length: f32,
}

fn format_spec(format: TapeFormat) -> Option<FormatSpec> {
    let spec = match format {
        TapeFormat::Vhs | TapeFormat::VhsC => FormatSpec {
            fm_ntsc: [3.4, 4.4],
            fm_pal: [3.8, 4.8],
            color_under_ntsc: 629.0,
            color_under_pal: 627.0,
            luma_bw_mhz: 3.0,
            channel_mhz: 5.5,
            speed_ntsc: 5.8,
            speed_pal: 4.85,
            media: MagneticMedia::Cobalt,
            noise: 0.022,
            connection: Connection::Composite,
            dropout_rate: 0.00028,
            dropout_length: 400.0,
        },
        TapeFormat::Svhs | TapeFormat::SvhsC => FormatSpec {
            fm_ntsc: [5.4, 7.0],
            fm_pal: [5.4, 7.0],
            color_under_ntsc: 629.0,
            color_under_pal: 627.0,
            luma_bw_mhz: 5.0,
            channel_mhz: 8.5,
            speed_ntsc: 5.8,
            speed_pal: 4.85,
            media: MagneticMedia::HighCobalt,
            noise: 0.0175,
            connection: Connection::SVideo,
            dropout_rate: 0.00028,
            dropout_length: 400.0,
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
            noise: 0.022,
            connection: Connection::Composite,
            dropout_rate: 0.00054,
            dropout_length: 200.0,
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
            noise: 0.02,
            connection: Connection::Composite,
            dropout_rate: 0.00054,
            dropout_length: 200.0,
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
            noise: 0.022,
            connection: Connection::Composite,
            // Thin evaporated tape drops out more often.
            dropout_rate: 0.00095,
            dropout_length: 200.0,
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
            noise: 0.0175,
            connection: Connection::SVideo,
            dropout_rate: 0.00095,
            dropout_length: 200.0,
        },
        // Hi8 without the filter that keeps the luma out of the FM sound.
        TapeFormat::Hi8Xr => FormatSpec { luma_bw_mhz: 5.3, ..format_spec(TapeFormat::Hi8)? },
        TapeFormat::Betacam => FormatSpec {
            fm_ntsc: [4.4, 6.4],
            fm_pal: [4.4, 6.4],
            // No colour-under carrier: colour has its own track.
            color_under_ntsc: 688.0,
            color_under_pal: 685.0,
            luma_bw_mhz: 4.1,
            channel_mhz: 10.5,
            speed_ntsc: 6.9,
            speed_pal: 5.75,
            media: MagneticMedia::Cobalt,
            noise: 0.0075,
            connection: Connection::Component,
            dropout_rate: 0.00011,
            dropout_length: 500.0,
        },
        TapeFormat::BetacamSp => FormatSpec {
            fm_ntsc: [6.8, 8.8],
            fm_pal: [6.8, 8.8],
            // No colour-under carrier: colour has its own track.
            color_under_ntsc: 688.0,
            color_under_pal: 685.0,
            luma_bw_mhz: 5.5,
            channel_mhz: 14.0,
            speed_ntsc: 6.9,
            speed_pal: 5.75,
            media: MagneticMedia::MetalParticle,
            noise: 0.0045,
            connection: Connection::Component,
            dropout_rate: 0.00005,
            dropout_length: 500.0,
        },
        TapeFormat::Umatic => FormatSpec {
            fm_ntsc: [3.8, 5.4],
            fm_pal: [3.8, 5.4],
            color_under_ntsc: 688.0,
            color_under_pal: 686.0,
            luma_bw_mhz: 3.1,
            channel_mhz: 8.0,
            speed_ntsc: 10.26,
            speed_pal: 8.54,
            media: MagneticMedia::Cobalt,
            noise: 0.01,
            connection: Connection::Composite,
            dropout_rate: 0.00022,
            dropout_length: 400.0,
        },
        TapeFormat::UmaticSp => FormatSpec {
            fm_ntsc: [5.4, 7.0],
            fm_pal: [5.6, 7.2],
            color_under_ntsc: 688.0,
            color_under_pal: 984.0,
            luma_bw_mhz: 4.1,
            channel_mhz: 11.0,
            speed_ntsc: 10.26,
            speed_pal: 8.54,
            media: MagneticMedia::HighCobalt,
            noise: 0.009,
            connection: Connection::Composite,
            dropout_rate: 0.00014,
            dropout_length: 400.0,
        },
        // Records the composite signal itself; `luma_bw_mhz` covers the subcarrier too.
        TapeFormat::TypeC => FormatSpec {
            fm_ntsc: [7.06, 10.0],
            fm_pal: [7.16, 8.9],
            color_under_ntsc: 688.0,
            color_under_pal: 685.0,
            luma_bw_mhz: 5.5,
            channel_mhz: 16.0,
            speed_ntsc: 25.59,
            speed_pal: 21.39,
            media: MagneticMedia::Cobalt,
            noise: 0.007,
            connection: Connection::Composite,
            dropout_rate: 0.00008,
            dropout_length: 200.0,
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
    params.encoder.luma_bw_mhz = match (format, tv) {
        // The camera feeds the recorder directly, without the broadcast limit.
        (TapeFormat::Hi8Xr, _) => 6.0,
        (_, TvStandard::Pal) => 5.0,
        _ => 4.2,
    };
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
    params.tape.dropout_length = spec.dropout_length;
    params.output.connection = spec.connection;
    // Studio decks also conceal noise bars, with the previous line and then gray.
    let studio = format.is_betacam() || format == TapeFormat::TypeC;
    params.tape.doc_noise_bars = studio;
    params.tape.doc_gray = studio;
    params.tape.doc_max_lines = if studio { 8.0 } else { 20.0 };
    if format.is_betacam() {
        // Colour-difference bandwidth and the FM range of the chroma track.
        let (bw, low, high) = if format == TapeFormat::BetacamSp { (2000.0, 5.6, 7.3) } else { (1500.0, 4.0, 5.7) };
        params.tape.chroma_bw_khz = bw;
        params.betacam.c_fm_low_mhz = low;
        params.betacam.c_fm_high_mhz = high;
    }
    match format {
        TapeFormat::Umatic | TapeFormat::UmaticSp => {
            params.tape.chroma_noise_ire = 0.4;
            params.tape.chroma_phase_noise_deg = 1.0;
            if format == TapeFormat::UmaticSp {
                params.tape.rf_saturation = 3.0;
            }
        }
        TapeFormat::TypeC => {
            params.tape.emphasis_db = 8.0;
            params.tape.emphasis_mhz = 0.42;
            params.tape.white_clip_ire = 250.0;
        }
        _ => {}
    }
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
            params.tape.dropout_rate = base.tape.dropout_rate + 2.5 / base.tape.dropout_length.max(1.0) * v2;
            params.tape.dropout_length = base.tape.dropout_length * (1.0 + 0.75 * v);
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
pub fn build(values: &Knobs) -> Result<Params, String> {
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

