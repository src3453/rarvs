//! 画面からのコマンド。名前と引数はデスクトップ版 (`src-tauri/src/lib.rs`) の Tauri のコマンドと同じ。

use crate::engine::{Engine, Pattern};
use crate::{debuglog, osd, scope, syncview};
use rarvs_ntsc::Params;
use rarvs_ntsc::params::{OsdParams, TvStandard};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Web 版にないコマンドのエラー (英訳は `src/lib/i18n/en-engine.ts`)
const UNAVAILABLE: &str = "この機能は Web 版では使えません。スタンドアロン版を使ってください";

fn parse<T: DeserializeOwned>(args: &str) -> Result<T, String> {
    serde_json::from_str(args).map_err(|e| e.to_string())
}

/// `set_params` の引数
pub(crate) fn parse_params(args: &str) -> Result<Params, String> {
    Ok(*parse::<SetParams>(args)?.params)
}

fn reply(v: impl serde::Serialize) -> Result<String, String> {
    serde_json::to_string(&v).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
struct SetParams {
    params: Box<Params>,
}

#[derive(Deserialize)]
struct Menu {
    markup: Option<String>,
}

#[derive(Deserialize)]
struct Open {
    req: OpenReq,
}

#[derive(Deserialize)]
struct OpenReq {
    kind: String,
}

#[derive(Deserialize)]
struct ScopeActive {
    active: bool,
    who: Option<u32>,
}

#[derive(Deserialize)]
struct Interval {
    ms: u32,
}

#[derive(Deserialize)]
struct Cue {
    page: String,
    show: bool,
}

#[derive(Deserialize)]
struct Preview {
    on: bool,
    page: Option<String>,
}

#[derive(Deserialize)]
struct Layout {
    params: OsdParams,
    standard: TvStandard,
    hd: bool,
    wide: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScopeLines {
    after: u64,
    channels: u32,
    line: usize,
    count: usize,
    max_fields: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncView {
    after: u64,
    width: f64,
    phase: f64,
    frame: bool,
    anchor: u8,
    sync: bool,
    pre_lines: f64,
    hold: Option<f64>,
}

impl Engine {
    pub fn invoke(&mut self, cmd: &str, args: &str) -> Result<String, String> {
        match cmd {
            "default_params" => reply(Params::default()),
            "get_params" => reply(&self.params),
            "set_params" => {
                self.set_params(parse_params(args)?);
                reply(())
            }
            "set_menu_osd" => {
                self.set_menu(parse::<Menu>(args)?.markup);
                reply(())
            }
            "open_source" => {
                let pattern = match parse::<Open>(args)?.req.kind.as_str() {
                    "pattern" => Pattern::Diagnostic,
                    "smpte" => Pattern::Smpte,
                    "ebu" => Pattern::Ebu,
                    _ => return Err(UNAVAILABLE.into()),
                };
                self.open_pattern(pattern);
                reply(())
            }
            "get_stats" => reply(&self.stats),
            "set_stats_interval" => {
                self.set_stats_interval(parse::<Interval>(args)?.ms);
                reply(())
            }
            "get_crt_info" => reply(json!({ "preset": "", "loading": false, "error": null, "gpu": null, "params": [] })),
            "set_scope_active" => {
                let a: ScopeActive = parse(args)?;
                self.set_scope_active(a.active, a.who.unwrap_or(1));
                reply(())
            }
            "osd_layout" => {
                let a: Layout = parse(args)?;
                let playout = self.director.lock().unwrap().playout();
                reply(osd::layout(&a.params, &playout, a.standard, a.hd, a.wide))
            }
            "osd_status" => {
                let mut status = self.director.lock().unwrap().status(&self.params.osd);
                if !self.params.osd.script.trim().is_empty() {
                    status.script_error = Some("Web 版ではスクリプト (Lua) は動きません".into());
                }
                reply(status)
            }
            "osd_cue" => {
                let a: Cue = parse(args)?;
                let cue = if a.show { rarvs_osd::Cue::Restart } else { rarvs_osd::Cue::Auto };
                self.director.lock().unwrap().cue(&a.page, cue);
                reply(())
            }
            "osd_preview" => {
                let a: Preview = parse(args)?;
                self.director.lock().unwrap().set_preview(a.on.then_some(a.page));
                reply(())
            }
            "debug_log_snapshot" => reply(debuglog::snapshot()),
            "debug_log_clear" => {
                debuglog::clear();
                reply(())
            }
            "startup_mode" => reply(Value::Null),
            "list_outputs" => reply(json!([])),
            // 相手になる機能がないので、受け取るだけ
            "set_monitor_volume" | "set_deck_sound" | "set_video_codec" | "set_ffmpeg_path" | "get_ffmpeg_info"
            | "set_viewport" | "set_audio_scope_active" => reply(()),
            _ => Err(UNAVAILABLE.into()),
        }
    }

    pub fn invoke_bytes(&mut self, cmd: &str, args: &str) -> Result<Vec<u8>, String> {
        match cmd {
            "get_scope_lines" => {
                let a: ScopeLines = parse(args)?;
                let fields = self.scope.newer(a.after, a.max_fields.min(scope::RING_FIELDS));
                Ok(scope::extract(&fields, a.channels, a.line, a.count))
            }
            "get_sync_view" => {
                let a: SyncView = parse(args)?;
                let Some(fields) = syncview::fields(&self.scope, a.after, a.frame) else {
                    return Ok(Vec::new());
                };
                let anchor = match a.anchor {
                    0 => syncview::Anchor::Field1,
                    1 => syncview::Anchor::Field2,
                    _ => syncview::Anchor::Either,
                };
                let req = syncview::SyncViewReq {
                    width: a.width,
                    phase: a.phase,
                    frame: a.frame,
                    anchor,
                    sync: a.sync,
                    pre_lines: a.pre_lines,
                    hold: a.hold,
                };
                Ok(syncview::render(&fields, &req).map_or_else(Vec::new, |i| i.to_bytes()))
            }
            _ => Err(UNAVAILABLE.into()),
        }
    }
}
