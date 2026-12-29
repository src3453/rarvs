//! カラーキラーの判定方式を選べるようになる前に保存したプリセットが、当時の動作のまま読めること

use rarvs_ntsc::Params;
use rarvs_ntsc::params::ColorKillerMode;

/// 設定の既定は位相判定。設定がない古いプリセットは、保存した当時の振幅判定・閾値で動く
#[test]
fn old_presets_keep_the_amplitude_mode() {
    let mut p = Params::default();
    assert_eq!(p.decoder.color_killer_mode, ColorKillerMode::Phase);
    assert_eq!(p.decoder.color_killer_threshold_ire, 3.0);
    p.decoder.color_killer_threshold_ire = 7.5;

    let mut json = serde_json::to_value(&p).unwrap();
    let same: Params = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(same.decoder.color_killer_mode, ColorKillerMode::Phase);

    json["decoder"].as_object_mut().unwrap().remove("color_killer_mode");
    let old: Params = serde_json::from_value(json).unwrap();
    assert_eq!(old.decoder.color_killer_mode, ColorKillerMode::Amplitude);
    assert_eq!(old.decoder.color_killer_threshold_ire, 7.5);
}
