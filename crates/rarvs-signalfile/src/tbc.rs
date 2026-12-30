//! ld-decode / vhs-decode が書き出す `.tbc` の読み込み。
//!
//! 16 bit 符号なし LE、4fsc、1 フィールド 263 (PAL は 313) ライン。第 1 フィールドはライン 1、第 2 フィールドは
//! ライン 264 (314) から始まる。隣の `.tbc.json` があれば、フィールドの偶奇とレベルをそこから読む。
//! vhs-decode は輝度と色を別のファイル (`名前.tbc` と `名前_chroma.tbc`) に分ける。

use crate::{Decoded, Field, Quality, SignalSpec};
use rarvs_core::timing::{Standard, TvStandard};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// `.tbc.json` から使う値
#[derive(Clone, Debug, Default)]
pub(crate) struct Sidecar {
    pub pal: Option<bool>,
    pub width: Option<usize>,
    pub height: Option<usize>,
    /// 100 IRE とブランキングのコード
    white: Option<f32>,
    blank: Option<f32>,
    /// フィールドごとの、第 1 フィールドか
    first: Vec<bool>,
}

pub(crate) fn sidecar(path: &Path) -> Option<Sidecar> {
    let mut name = path.as_os_str().to_owned();
    name.push(".json");
    let v: Value = serde_json::from_reader(std::io::BufReader::new(File::open(name).ok()?)).ok()?;
    let p = v.get("videoParameters")?;
    let num = |k: &str| p.get(k).and_then(Value::as_f64);
    let system = p.get("system").and_then(Value::as_str);
    Some(Sidecar {
        pal: p.get("isSourcePal").and_then(Value::as_bool).or(system.map(|s| s == "PAL")),
        width: num("fieldWidth").map(|v| v as usize),
        height: num("fieldHeight").map(|v| v as usize),
        white: num("white16bIre").map(|v| v as f32),
        blank: num("blanking16bIre").map(|v| v as f32),
        first: v
            .get("fields")
            .and_then(Value::as_array)
            .map(|f| f.iter().map(|f| f.get("isFirstField").and_then(Value::as_bool).unwrap_or(false)).collect())
            .unwrap_or_default(),
    })
}

/// `名前.tbc` の隣にある色のファイル
pub fn companion_chroma(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?;
    let p = path.with_file_name(format!("{stem}_chroma.tbc"));
    (!stem.ends_with("_chroma") && p.is_file()).then_some(p)
}

/// 1 フィールドのバイト数
pub(crate) fn field_bytes(s: &Standard) -> u64 {
    (s.raster_lines * s.line_samples * 2) as u64
}

/// 色のファイルの中央のコード
const CHROMA_ZERO: f32 = 32768.0;

pub struct TbcReader {
    std: &'static Standard,
    luma: File,
    chroma: Option<File>,
    fields: u64,
    first: Vec<bool>,
    /// 0 IRE のコードと、1 IRE あたりのコード
    blank: f32,
    per_ire: f32,
    /// 次に出すフィールド
    next: u64,
}

impl TbcReader {
    pub fn open(spec: &SignalSpec, seconds: f64) -> Result<Self, String> {
        let s = spec.standard.spec();
        let open = |p: &Path| File::open(p).map_err(|e| format!("{}: {e}", p.display()));
        let luma = open(&spec.path)?;
        let chroma = spec.chroma.as_deref().map(open).transpose()?;
        let count = |f: &File| f.metadata().map(|m| m.len() / field_bytes(s)).map_err(|e| e.to_string());
        let mut fields = count(&luma)?;
        if let Some(c) = &chroma {
            fields = fields.min(count(c)?);
        }
        if fields < 2 {
            return Err("TBC ファイルにフィールドが足りません".into());
        }
        let side = sidecar(&spec.path).unwrap_or_default();
        if side.width.is_some_and(|w| w != s.line_samples) || side.height.is_some_and(|h| h != s.raster_lines) {
            return Err("TBC ファイルのフィールドの大きさが、選んだテレビ方式と合いません".into());
        }
        // 10 bit の 4fsc デジタルコンポジットのレベルを 64 倍したもの (ブランキングと白)
        let (blank, white) = match s.kind {
            TvStandard::Ntsc => (15360.0, 51200.0),
            TvStandard::Pal => (16384.0, 54016.0),
        };
        let (blank, white) = (side.blank.unwrap_or(blank), side.white.unwrap_or(white));
        if white - blank < 1000.0 {
            return Err("TBC ファイルの信号レベルが正しくありません".into());
        }
        let next = ((seconds.max(0.0) * s.field_rate as f64) as u64).min(fields);
        Ok(Self { std: s, luma, chroma, fields, first: side.first, blank, per_ire: (white - blank) / 100.0, next })
    }

    pub fn duration(&self) -> f64 {
        self.fields as f64 / self.std.field_rate as f64
    }

    fn parity(&self, k: u64) -> u8 {
        self.first.get(k as usize).map_or((k & 1) as u8, |first| !first as u8)
    }

    pub fn next_field(&mut self) -> Result<Option<Decoded>, String> {
        let k = self.next;
        if k >= self.fields {
            return Ok(None);
        }
        self.next += 1;
        let s = self.std;
        let ls = s.line_samples;
        let mut field = Field::new(s);
        field.set_index(self.parity(k) as u64);
        // バッファの末尾 (次の垂直同期のあたり) は、次のフィールドの頭にある
        let own = s.raster_first_line[field.parity as usize] - 1 - if field.parity == 0 { 0 } else { s.raster_lines };
        let split = s.raster_lines - own;
        // 第 1 フィールドの次は、ライン raster_lines + 1 から。第 2 の次は、次のフレームのライン 1 から
        let gap = if field.parity == 0 { 0 } else { 2 * s.raster_lines - s.frame_total_lines };
        let split = split - gap;
        let has_next = k + 1 < self.fields;
        let (blank, scale) = (self.blank, 1.0 / self.per_ire);
        let size = field_bytes(s);
        let mut bytes = Vec::new();
        let mut fill = |f: &mut File, out: &mut [f32], zero: f32| -> Result<(), String> {
            let mut part = |at: u64, out: &mut [f32]| -> std::io::Result<()> {
                bytes.resize(out.len() * 2, 0);
                f.seek(SeekFrom::Start(at))?;
                f.read_exact(&mut bytes)?;
                for (o, b) in out.iter_mut().zip(bytes.chunks_exact(2)) {
                    *o = (u16::from_le_bytes([b[0], b[1]]) as f32 - zero) * scale;
                }
                Ok(())
            };
            let (a, b) = out.split_at_mut(split * ls);
            let r = part(k * size + (own * ls * 2) as u64, a);
            let r = if has_next { r.and_then(|_| part((k + 1) * size, b)) } else { r };
            r.map_err(|e| format!("信号ファイルを読めません: {e}"))
        };
        fill(&mut self.luma, &mut field.data, blank)?;
        if let Some(c) = &mut self.chroma {
            field.set_separate(true);
            fill(c, &mut field.chroma, CHROMA_ZERO)?;
        }
        let quality = Quality { lines: 1.0, vsync: true, measured_rate: 0.0, burst: 1.0 };
        Ok(Some(Decoded { field, time: k as f64 / s.field_rate as f64, quality }))
    }
}
