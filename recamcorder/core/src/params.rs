//! All parameters of the engine for the add-on: the values that result from
//! the sliders and an override file, and edits of that file.

use rarvs_ffi::knobs::{Knobs, build};
use rarvs_fx::params::AudioMode;
use rarvs_ntsc::Params;
use rarvs_ntsc::params::AudioParams;
use serde_json::{Map, Value};

/// The one list of fixed length: its values are addressed one by one, like
/// "tape.luma_eq.bands.0.gain_db".
const EQ: &str = "tape.luma_eq.bands";
const EQ_BANDS: usize = 4;

fn object(text: &str) -> Result<Map<String, Value>, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => Ok(map),
        // How Lua writes an empty table.
        Ok(Value::Array(list)) if list.is_empty() => Ok(Map::new()),
        Ok(_) => Err("the parameter file must hold a JSON object".into()),
        Err(e) => Err(format!("the parameter file is not valid JSON: {e}")),
    }
}

/// The sound track that fits the tape format and the sliders, which by
/// themselves only change the picture.
fn audio(knobs: &Knobs) -> AudioParams {
    let part = |v: f64| if v.is_finite() { v.clamp(0.0, 100.0) as f32 / 100.0 } else { 0.0 };
    let (wear, noise, shake) = (part(knobs.wear), part(knobs.noise), part(knobs.shake));
    let mut p = AudioParams {
        hiss_db: -58.0 + 26.0 * noise,
        hifi_rf_noise_db: -77.0 + 30.0 * noise,
        dropout_rate: 2.0 * wear * wear,
        head_spacing_um: 1.5 * wear,
        wow_pct: 0.05 + 0.9 * shake * shake,
        flutter_pct: 0.04 + 0.5 * shake * shake,
        digital_error_rate: 2.0 * wear * wear,
        ..AudioParams::default()
    };
    match knobs.format_index {
        // Video8 and Hi8 (XR too) record FM sound with the video heads.
        4 | 5 | 13 => p.mode = AudioMode::Hifi,
        // The long-play sound mode of DV: 32 kHz, 12 bits.
        6 | 7 => (p.mode, p.sample_rate_hz, p.bits) = (AudioMode::Digital, 32000.0, 12),
        // Betacam runs its tape three times as fast as VHS.
        8 | 9 => (p.tape_speed, p.high_cut_hz, p.low_cut_hz) = (3.0, 15000.0, 40.0),
        // U-matic runs at 95.3 mm/s, 1-inch Type C at 244 mm/s (VHS: 33.35).
        10 | 11 => (p.tape_speed, p.high_cut_hz, p.low_cut_hz) = (2.9, 15000.0, 50.0),
        12 => (p.tape_speed, p.high_cut_hz, p.low_cut_hz) = (7.3, 15000.0, 40.0),
        _ => {}
    }
    p
}

/// `knobs` is JSON for `rarvs_ffi::knobs::Knobs`, `overrides` JSON merged over
/// the parameters they give.
pub fn effective(knobs: &str, overrides: &str) -> Result<Params, String> {
    let mut knobs: Knobs = serde_json::from_str(knobs).map_err(|e| format!("invalid settings: {e}"))?;
    let mut all = object(overrides)?;
    let mut sound = serde_json::to_value(audio(&knobs)).map_err(|e| e.to_string())?;
    if let (Some(Value::Object(own)), Some(sound)) = (all.remove("audio"), sound.as_object_mut()) {
        sound.extend(own);
    }
    all.insert("audio".into(), sound);
    knobs.overrides = Value::Object(all).to_string();
    let params = build(&knobs)?;
    if params.hd() {
        return Err("MUSE and W-VHS are not available in the game".into());
    }
    Ok(params)
}

/// The same without what the sliders for the tape do. They also touch the
/// signal and the colour of the TV, which a picture without a tape must not get.
pub fn clean(knobs: &str, overrides: &str) -> Result<Params, String> {
    let mut knobs = object(knobs)?;
    for slider in ["wear", "noise", "shake", "fade"] {
        knobs.insert(slider.into(), Value::from(0.0));
    }
    effective(&Value::Object(knobs).to_string(), overrides)
}

fn flatten(prefix: &str, value: &Value, out: &mut Map<String, Value>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten(&path, value, out);
            }
        }
        Value::Array(list) if list.len() == EQ_BANDS && prefix == EQ => {
            for (i, band) in list.iter().enumerate() {
                flatten(&format!("{prefix}.{i}"), band, out);
            }
        }
        // Lua cannot tell an empty list from an empty object: keep the text.
        Value::Array(_) | Value::Null => drop(out.insert(prefix.into(), Value::String(value.to_string()))),
        value => drop(out.insert(prefix.into(), value.clone())),
    }
}

/// One flat JSON object, "tape.fm_noise": 0.1 and so on.
pub fn flat(params: &Params) -> Result<String, String> {
    let mut out = Map::new();
    flatten("", &serde_json::to_value(params).map_err(|e| e.to_string())?, &mut out);
    Ok(Value::Object(out).to_string())
}

/// The paths set in an override file, as a flat object.
pub fn flat_overrides(overrides: &str) -> Result<String, String> {
    let mut out = Map::new();
    flatten("", &Value::Object(object(overrides)?), &mut out);
    Ok(Value::Object(out).to_string())
}

/// Set (`value` is JSON) or remove (None) one parameter in an override file;
/// returns the new text.
pub fn edit(overrides: &str, path: &str, value: Option<&str>) -> Result<String, String> {
    let mut all = object(overrides)?;
    if let Some(at) = path.strip_prefix(EQ).filter(|at| !at.is_empty()) {
        return edit_eq(all, &at.replace('.', "/"), value);
    }
    let keys: Vec<&str> = path.split('.').collect();
    let (last, parents) = keys.split_last().ok_or("no parameter named")?;
    match value {
        Some(value) => {
            let defaults = serde_json::to_value(Params::default()).map_err(|e| e.to_string())?;
            let default = keys.iter().try_fold(&defaults, |v, key| v.get(key));
            let default = default.filter(|v| !v.is_object()).ok_or(format!("unknown parameter {path}"))?;
            let mut value: Value = serde_json::from_str(value).map_err(|e| format!("{path}: {e}"))?;
            // A whole number must not be written as 3.0.
            if let (true, Some(v)) = (default.is_i64() || default.is_u64(), value.as_f64()) {
                value = Value::from(v.round() as i64);
            }
            let mut slot = &mut all;
            for key in parents {
                let next = slot.entry(*key).or_insert_with(|| Value::Object(Map::new()));
                if !next.is_object() {
                    *next = Value::Object(Map::new());
                }
                slot = next.as_object_mut().ok_or("not an object")?;
            }
            slot.insert((*last).into(), value);
        }
        None => remove(&mut all, &keys),
    }
    serde_json::to_string_pretty(&Value::Object(all)).map_err(|e| e.to_string())
}

fn edit_eq(mut all: Map<String, Value>, at: &str, value: Option<&str>) -> Result<String, String> {
    let defaults = serde_json::to_value(Params::default().tape.luma_eq.bands).map_err(|e| e.to_string())?;
    let own = all.get("tape").and_then(|v| v.get("luma_eq")).and_then(|v| v.get("bands")).cloned();
    let mut bands = own.unwrap_or_else(|| defaults.clone());
    let default = defaults.pointer(at).ok_or("unknown equalizer value")?.clone();
    let value = value.map_or(Ok(default), serde_json::from_str).map_err(|e| e.to_string())?;
    *bands.pointer_mut(at).ok_or("the equalizer in the parameter file is incomplete")? = value;
    if bands == defaults {
        remove(&mut all, &EQ.split('.').collect::<Vec<_>>());
        return serde_json::to_string_pretty(&Value::Object(all)).map_err(|e| e.to_string());
    }
    edit(&Value::Object(all).to_string(), EQ, Some(&bands.to_string()))
}

/// Take out one value and the groups that become empty with it.
fn remove(map: &mut Map<String, Value>, keys: &[&str]) {
    match keys {
        [] => {}
        [key] => drop(map.remove(*key)),
        [key, rest @ ..] => {
            if let Some(Value::Object(inner)) = map.get_mut(*key) {
                remove(inner, rest);
                if inner.is_empty() {
                    map.remove(*key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = include_str!("../../gmod/addon/data_static/recamcorder/params.json");

    fn controls() -> Vec<Value> {
        let groups: Vec<Value> = serde_json::from_str(LIST).unwrap();
        groups.iter().flat_map(|g| g["c"].as_array().unwrap().clone()).collect()
    }

    fn defaults() -> Map<String, Value> {
        serde_json::from_str(&flat(&Params::default()).unwrap()).unwrap()
    }

    /// Fails when a parameter was added to the engine: run generate-params.mjs.
    #[test]
    fn the_list_covers_every_parameter() {
        let listed: Vec<String> = controls().iter().map(|c| c["p"].as_str().unwrap().to_string()).collect();
        let app_only = ["muse.", "wvhs.", "crt.", "image.", "source.", "deck.", "dvd.gpu", "audio.mono", "audio.codec_kbps", "output.screen_aspect", "output.aspect_mode", "output.bars."];
        let defaults = defaults();
        let missing: Vec<_> =
            defaults.keys().filter(|p| !listed.contains(p) && !app_only.iter().any(|a| p.starts_with(a))).collect();
        assert!(missing.is_empty(), "not in the list: {missing:?}");
        let unknown: Vec<_> = listed.iter().filter(|p| !defaults.contains_key(*p)).collect();
        assert!(unknown.is_empty(), "not in the engine: {unknown:?}");
    }

    /// Every value the window offers must be accepted.
    #[test]
    fn every_offered_value_fits() {
        for c in controls() {
            let path = c["p"].as_str().unwrap();
            let values: Vec<String> = match c["k"].as_str().unwrap() {
                "range" => vec![c["min"].to_string(), format!("{:.4}", c["max"].as_f64().unwrap())],
                "bool" => vec!["true".into(), "false".into()],
                "select" => c["o"].as_array().unwrap().iter().map(|o| o["v"].to_string()).collect(),
                "json" => vec!["[]".into()],
                _ => vec!["\"text\"".into()],
            };
            for value in values {
                let text = edit("", path, Some(&value)).unwrap();
                effective("{}", &text).unwrap_or_else(|e| panic!("{path} = {value}: {e}"));
            }
        }
    }

    #[test]
    fn edits_keep_the_rest() {
        let text = edit(r#"{"tape":{"fm_noise":0.5},"mine":1}"#, "tape.rf_drive_hc", Some("2.5")).unwrap();
        let text = edit(&text, "dubs", Some("3.0")).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value, serde_json::json!({"tape":{"fm_noise":0.5,"rf_drive_hc":2.5},"mine":1,"dubs":3}));
        let text = edit(&edit(&text, "tape.rf_drive_hc", None).unwrap(), "tape.fm_noise", None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({"mine":1,"dubs":3}));
        let eq = edit(&text, "tape.luma_eq.bands.2.gain_db", Some("6")).unwrap();
        assert_eq!(effective("{}", &eq.replace("\"mine\": 1,", "")).unwrap().tape.luma_eq.bands[2].gain_db, 6.0);
        assert_eq!(edit(&eq, "tape.luma_eq.bands.2.gain_db", None).unwrap(), text);
        assert!(edit("", "tape.no_such", Some("1")).is_err() && edit("", "tape", Some("1")).is_err());
    }

    #[test]
    fn overrides_win_over_the_format() {
        let hifi = effective(r#"{"format_index":4}"#, "").unwrap();
        assert_eq!(hifi.audio.mode, AudioMode::Hifi);
        let p = effective(r#"{"format_index":4,"noise":0}"#, r#"{"audio":{"mode":"linear"}}"#).unwrap();
        assert_eq!((p.audio.mode, p.audio.hiss_db), (AudioMode::Linear, -58.0));
    }
}
