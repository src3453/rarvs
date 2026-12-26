//! Map OpenFX parameter values onto `rarvs_ntsc::Params`. The mapping itself
//! lives in `rarvs_ffi::knobs`, shared with the Blender add-on.

use rarvs_ffi::knobs::{self, Knobs};
use rarvs_ntsc::params::Params;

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

/// Build the full simulation parameter set from one OFX snapshot.
///
/// Returns an error when the advanced JSON override cannot be parsed or does
/// not match the `Params` schema; callers should report it and keep the last
/// good parameters.
pub fn build(values: &Values) -> Result<Params, String> {
    knobs::build(&Knobs {
        standard_index: values.standard_index,
        format_index: values.format_index,
        wear: values.wear,
        noise: values.noise,
        shake: values.shake,
        fade: values.fade,
        seed: values.seed,
        overrides: values.overrides.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_ntsc::params::{Connection, LumaModel, MagneticMedia, TapeFormat, TvStandard};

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
    fn later_formats_follow_their_base() {
        let at = |index| build(&Values { format_index: index, ..Values::default() }).unwrap();
        let (vhs, svhs, hi8) = (at(0), at(1), at(5));
        let (xr, vhs_c, svhs_c) = (at(13), at(14), at(15));
        assert_eq!([xr.tape.format, vhs_c.tape.format, svhs_c.tape.format], [TapeFormat::Hi8Xr, TapeFormat::VhsC, TapeFormat::SvhsC]);
        assert_eq!((xr.tape.fm_white_mhz, xr.tape.luma_bw_mhz, xr.encoder.luma_bw_mhz), (hi8.tape.fm_white_mhz, 5.3, 6.0));
        assert_eq!(vhs_c.tape, rarvs_ntsc::params::TapeParams { format: TapeFormat::VhsC, ..vhs.tape });
        assert_eq!(svhs_c.tape, rarvs_ntsc::params::TapeParams { format: TapeFormat::SvhsC, ..svhs.tape });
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
        // The lost amount is rate times length: about 40 times that of a good tape.
        let lost = |p: &Params| p.tape.dropout_rate * p.tape.dropout_length;
        assert!(lost(&params) > 30.0 * lost(&build(&Values::default()).unwrap()));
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
