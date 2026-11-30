# rarvs-ld（LaserDisc）実装計画

## Context

`crates/rarvs-ld` を新設し、LaserDisc（LaserVision）の再生を「CAV/CLV のディスク機構 → ビデオ FM 伝送路 → VBI の 24/40 bit コード → 受像機」まで通す。入力映像はディスクに記録された番組として扱い、**Disc Rot・ゴミ・傷**をディスク座標上の固定欠陥として再現する。NTSC と PAL の両方、映像のみ（音声信号は作らない）。

- 規格の根拠は **IEC 60857:1986（NTSC）+ Amd 2**、**IEC 60856:1986（PAL）+ Amd 2**。数値は 45_1575.pdf（金丸「レーザディスクの規格」, テレビジョン学会誌 45-12）、機構・ピックアップは 26_145/147/149.pdf（超小型ピックアップ 1〜3）と 137_772.pdf（LD 史）、広帯域 LD は 24_187.pdf を参照する。広帯域 LD は規格化されていない試作なので実装しない。
- ライセンス: このリポジトリは MIT。参照した **ld-decode / videosynth は GPL-3.0-or-later** であり、コード・表・コメントの流用はしない。IEC 規格値・論文の事実（搬送波周波数、ビット配置、時間など）だけを根拠に独自実装する。GPL 実装を挙動照合に使う場合も外部バイナリに限り、リポジトリへ取り込まない（`rarvs-muse/tools/museld_blackbox` と同じ扱い）。IEC 規格・論文本文の転載はせず、出典を doc コメントに書く。
- 対象は**プログラム領域の連続再生のみ**。リードイン/リードアウト、シーク、スチル、音声の復調、VIRS/ITS は実装しない。VBI のうち 24-bit / 40-bit コードとホワイトフラグだけを書き、予約ラインの残りはブランキングのままにする。

## Approach

### 1. クレート基盤とパラメータ

作るファイル:

- `crates/rarvs-ld/Cargo.toml`
  - `name = "rarvs-ld"`, `license.workspace = true`
  - deps: `rarvs-core`, `rarvs-composite`, `rarvs-tape`, `rarvs-fx`, `rayon.workspace`, `serde.workspace`
  - dev-deps: `serde_json.workspace`
- `Cargo.toml`（workspace）: `members` に `crates/rarvs-ld` を追加。`[profile.dev.package.rarvs-ld] opt-level = 3` を追加。
- `crates/rarvs-ntsc/Cargo.toml`: `rarvs-ld = { path = "../rarvs-ld" }`。
- `src-tauri/Cargo.toml`: `rarvs-ld = { path = "../crates/rarvs-ld" }`。
- `crates/rarvs-ld/src/lib.rs`: モジュール宣言とクレート doc（出典・信号経路・対象外）。
  ```text
  pub mod disc;
  pub mod format;
  pub mod params;
  pub mod signal;
  pub mod vbi;
  mod sim;
  pub use format::{LdFormat, LdTime};
  pub use params::{LdAudioMode, LdChannelParams, LdDefectParams, LdDiscParams, LdDiscSize, LdDiscType, LdParams, LdSide};
  pub use sim::{LdSim, LdStats};
  ```
- `crates/rarvs-ld/src/params.rs`: `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]`, すべて `#[serde(default)]`。enum は `#[serde(rename_all = "snake_case")]`。

`LdParams` の形と既定値（GUI の path はこの名前をそのまま使う）:

| フィールド | 型 | 既定 | 範囲/意味 |
|---|---|---|---|
| `enabled` | bool | false | LD 経路を使う |
| `disc.disc_type` | `LdDiscType` | `Cav` | `cav` / `clv` |
| `disc.size` | `LdDiscSize` | `Inch12` | `12_inch` / `8_inch`（8" は最大半径 96mm） |
| `disc.side` | `LdSide` | `Side1` | `side_1` / `side_2`（ステータスコードのみ） |
| `disc.track_pitch_um` | f32 | 1.6 | 1.4–2.0 |
| `disc.linear_velocity_mps` | f32 | 0.0 | 0 = 自動（NTSC 11.0 / PAL 9.0）。CLV のみ使用 |
| `disc.start_picture` | u32 | 1 | CAV の最初のピクチャ番号。0 は 1 に丸める |
| `disc.chapter` | u8 | 1 | 0–79 |
| `disc.cx` | bool | true | ステータスコード DC/BA |
| `disc.audio_mode` | `LdAudioMode` | `Stereo` | stereo/mono/bilingual/ch1_mono_dump |
| `disc.teletext` | bool | false | ステータス X33 |
| `disc.copy_permitted` | bool | false | ステータス X34（false = コピー禁止） |
| `channel.cnr_db` | f32 | 42.0 | RF 搬送波対雑音比 |
| `channel.response_mhz` | f32 | 0.0 | 0 = 自動（NTSC 4.2 / PAL 5.0）。再生低域の帯域 |
| `channel.tbe_scale` | f32 | 1.0 | 規格の時間軸誤差に対する倍率 |
| `channel.tbc` | bool | true | プレイヤーの TBC |
| `channel.tbc_window_us` | f32 | 12.0 | TBC の補正範囲（片側 µs） |
| `channel.doc` | bool | true | ドロップアウト補償 |
| `channel.doc_threshold_db` | f32 | 8.0 | DOC が検出する RF 低下 |
| `defects.pinholes` | u32 | 100 | プレス起因の微小欠陥（個/面） |
| `defects.dust` | u32 | 40 | ゴミ（個/面） |
| `defects.dust_size_um` | f32 | 120.0 | ゴミ直径の中央値（対数正規、σ=0.5、10µm–3mm に clamp） |
| `defects.scratches` | u32 | 0 | 傷（本/面） |
| `defects.scratch_length_mm` | f32 | 12.0 | 傷の長さ |
| `defects.scratch_width_um` | f32 | 30.0 | 傷の幅 |
| `defects.scratch_radial` | f32 | 0.5 | 0 = 円周方向、1 = 半径方向。各傷で確率として使う |
| `defects.rot_areas` | u32 | 0 | Disc Rot の領域（箇所/面） |
| `defects.rot_size_mm` | f32 | 8.0 | ロット領域の半径 |
| `defects.rot_severity` | f32 | 0.5 | 0–1。ピンホール密度と反射率低下 |

`LdAudioMode` の X4 値は `Stereo=0x0`, `Mono=0x1`, `Bilingual=0x3`, `Ch1MonoDump=0x8`。
`LdDiscSize` は `#[serde(rename = "12_inch")] Inch12` / `#[serde(rename = "8_inch")] Inch8`、`LdSide` は `#[serde(rename = "side_1")] Side1` / `#[serde(rename = "side_2")] Side2`（GUI の select 値と JSON を一致させる）。

`crates/rarvs-ntsc/src/params.rs`: `pub use rarvs_ld::LdParams;` を追加し、`Params` に `pub ld: LdParams` を追加（`#[serde(default)]` は構造体側で済み）。`Params::default()` と serde の往復で `ld` が入ることをテストする（既存の params テストに追加）。

### 2. `format.rs` — 規格値

`Spec` を1つ返す `pub fn spec(pal: bool) -> &'static Spec`。値は以下で固定する（コメントに IEC 条項を書く）。

| 項目 | NTSC | PAL |
|---|---|---|
| ブランキング搬送波 | 8.1 MHz | 7.1 MHz |
| 同期先端 | 7.614285714 MHz（8.1 − 1.7×40/140） | 6.757142857 MHz（7.1 − 0.8×(300/7)/100） |
| ホワイトピーク | 9.314285714 MHz（8.1 + 1.7×100/140） | 7.9 MHz |
| ビデオ FM 偏差 | 1.7 MHz（シンク→ホワイト） | 0.8 MHz（ブランキング→ホワイト） |
| ビデオプリエンファシス t1/t2 | 320 / 120 ns | 400 / 100 ns |
| 再生帯域の既定 | 4.2 MHz | 5.0 MHz |
| 24-bit コード開始 | 0.188H（通常）/ 0.172H（ステータス・CLV コード） | 同左 |
| 24-bit ビット長 / 立ち上がり | 2 µs / 225 ns | 同左 |
| 40-bit FM 開始 / ビット長 | 0.215H / 1 µs | なし |
| ホワイトフラグ | 開始 0.160H、長さ 0.790H | なし |
| PAL パイロット | なし | 3.75 MHz、p=0.5 µs、q=13.5 周期、r=6 周期、p-p = 6/7×(blank→white) |
| CAV 回転 | フィールドレート/2（29.97/2 Hz） | 25/2 Hz |
| CLV 線速度の既定 | 11.0 m/s（規格 10.1–11.4） | 9.0 m/s（規格 8.4–9.5） |
| 時間軸誤差 p-p | CAV 55mm 10 µs → 145mm 4 µs、CLV 10 µs（30Hz/10Hz） | CAV 12 → 4.6 µs、CLV 12 µs（25/9Hz） |
| ディスク半径 | 番組開始 55mm、12" 最大 145mm、8" 最大 96mm | 同左 |

- `LdFormat` は `active_width`, `frame_lines`, `field_rate_num`, `field_rate_den`, `pal` を持つ。`LdFormat::ntsc(active_width)` は `field_rate_num=60000, field_rate_den=1001`、`LdFormat::pal(active_width)` は `50, 1`。`std() -> &'static Standard`、`frame_rate()`、`image_size()` を実装（`VcdFormat` と同じ形）。
- `LdTime { hours: u8, minutes: u8, seconds: u8, frame: u8 }` と `pub fn time_code(frame: u64, pal: bool) -> LdTime`。
  - 実時間で求める: `t = frame × (pal ? 1/25 : 1001/30000)` 秒。`h = (t/3600) as u8`（0..9 に clamp）、`m = ((t/60) as u64 % 60) as u8`、`s = (t as u64 % 60) as u8`、`frame = ((t - floor(t)) × (pal ? 25 : 30)) as u8`（0..24 / 0..29）。
  - これは NTSC の 29.97 と 30 フレーム秒の差を実時間側で吸収する（規格の色時間誤差補正の意図）。30 フレーム秒の名目カウントにはしない。
- `pub fn auto_linear_velocity(pal: bool) -> f32` = 11.0 / 9.0。
- `pub fn tbe_pk_pk_us(pal: bool, cav: bool, radius_mm: f32) -> f32`: CAV は半径で線形補間、CLV は一定。
- `pub fn pre_emphasis(t1, t2, x, prev_x, prev_y) -> y`（下記 5.）は `signal.rs` に置く。

テスト: `ntsc_carrier_endpoints`（±1 Hz）、`pal_carrier_endpoints`、`pal_pilot_frequency`、`time_code_ntsc_30_frames`（frame=30 → seconds=1, frame=0）、`tbe_at_radius`（55/145 で表の値）。

### 3. `vbi.rs` — 24-bit バイフェーズ + NTSC 40-bit FM

#### 3.1 24-bit コード

- 値（6 ニブル、MSB 先送り）:
  - CAV ピクチャ: `0xF00000 | X1<<16 | X2<<12 | X3<<8 | X4<<4 | X5`（X1..X5 は十進 5 桁の BCD）。
  - CLV 時間: `0xF00000 | h<<16 | 0xDD00 | (m/10)<<4 | m%10`。
  - CLV ピクチャ: `0x800000 | (0xA + s/10)<<16 | 0xE000 | (s%10)<<8 | (f/10)<<4 | f%10`。
  - CLV コード: `0x87FFFF`。
  - チャプタ: `0x800000 | X1<<16 | X2<<12 | 0xDDD`、`X1 = 0x8 | (chapter/10)`（ストップビット 1）、`X2 = chapter%10`。
  - ステータス: `0x800000 | (cx ? 0xDC : 0xBA)<<12 | x3<<8 | x4<<4 | x5`。
    - `x3 = (size8<<3) | (side2<<2) | (teletext<<1) | copy_permitted`。`size8 = (p.size == Inch8)`、`side2 = (p.side == Side2)`。
    - `x4 = audio_mode` の上記値。
    - `x5` は X4 の拡張 (8,4) ハミング: `d1..d4 = x4 の bit3..0`、`x5 = (d1^d2^d4)<<3 | (d1^d3^d4)<<2 | (d2^d3^d4)<<1 | (d1^d2^d3)`。`x4=0 → x5=0`（例 `8DC000`）。
- 波形:
  - 1 ビット = 2 µs。セル前半は `!bit`、後半は `bit`（bit=1 は中央で立ち上がり、bit=0 は立ち下がり）。同じビットが続くときはセル境界でも遷移する。セル境界は `round(i × 2µs × fs)`、中央は `round((i+0.5) × 2µs × fs)` で丸め、ドリフトさせない。
  - レベルは 0 / 100 IRE。遷移は 225 ns の余弦エッジ。
  - 開始サンプル: 通常 `round(0.188 × line_samples)`、ステータスと CLV コードだけ `round(0.172 × line_samples)`。ライン先頭（同期の立ち下がり）が 0。
- ライン配置（フレーム内ライン番号）:
  - フィールド 1: 16, 17, 18。フィールド 2: NTSC 279/280/281、PAL 329/330/331。
  - CAV: フィールド 1 の 16 = ステータス、17/18 = ピクチャ。フィールド 2 の 279 = ステータス、280/281 = チャプタ（ピクチャストップは出さないので 280 もチャプタ）。
  - CLV: フィールド 1 の 16 = CLV ピクチャ、17/18 = 時間。フィールド 2 の 279 = ステータス、280 = CLV コード、281 = チャプタ。
- `pub fn write_field(s: &Standard, field: &mut Field, frame: u64, parity: u8, p: &LdDiscParams)`:
  - `line_info(s, field.stream_line(l)).number` でフレーム内ライン番号を求め、該当ラインの `line_samples` 区間に書く。
  - 書き込みは `encode_field_full` の後（VBI は無効で呼ぶ）。予約ラインの他は触らない。

#### 3.2 NTSC 40-bit FM とホワイトフラグ

- ライン 10（フィールド 1）と 273（フィールド 2）。開始 0.215H、1 ビット 1 µs、レベル 0/100 IRE、遷移 135 ns。
- 40 ビット（0 始まり）:
  - 0..3 = `0,0,1,1`。
  - 4 = フィールド 1 なら 1、フィールド 2 なら 0。
  - 5..11 = `1,1,1,0,0,1,0`。
  - 12..15 = X5 の bit0..3、16..19 = X4、20..23 = X3、24..27 = X2、28..31 = X1（各 4 bit、LSB 先）。
  - 32 = 12..31 の 1 の数が偶数なら 1（12..32 の 1 の数を奇数にする）。
  - 33..39 = `0,0,0,1,1,0,1`。
- 波形: 開始は HIGH。bit=0 はセル全体を保持して末尾で反転。bit=1 はセル中央まで保持 → 反転 → セル末尾で戻す（パルス間隔 FM）。反転は 135 ns の余弦エッジ。
- CAV の値: ピクチャ番号。フィールド 0（各フレームの第 1 フィールド）は直前のピクチャ番号、フィールド 1 は現在の番号。フレーム 0 だけは両フィールドとも現在の番号。0–79999 で飽和。
- CLV の値: `X1X2=分`, `X3X4=秒`, `X5=0xD`（プログラム）。時間は `time_code`。
- ホワイトフラグ: ライン 11（フィールド 1）に 100 IRE 固定、開始 0.160H、長さ 0.790H、遷移 135 ns。フィールド 2 には出さない（プログラム領域）。
- PAL では 40-bit / ホワイトフラグを書かない。

#### 3.3 テスト用デコーダ

- `pub fn read_24bit(s, line: &[f32], start_sample: usize) -> Option<u32>`: 2 µs セルの中央前後 0.25 セルを 50 IRE で判定し、前半低→後半高を 1、前半高→後半低を 0 として 24 bit を読む。
- `pub fn read_40bit(s, line: &[f32], start_sample: usize) -> Option<[bool; 40]>`: 50 IRE の遷移時刻を集め、遷移間隔 < 0.75 µs を 1、それ以外を 0 として 40 bit を読む。
- テスト:
  - CAV frame 0（ピクチャ 1、チャプタ 1、CX on、12"、side 1、テレテキストなし、コピー禁止、ステレオ）: ライン 16 = `0x8DC000`、17/18 = `0xF00001`、279 = `0x8DC000`、280/281 = `0x881DDD`。
  - CLV frame 0: ライン 16 = `0x8AE000`、17/18 = `0xF0DD00`、279 = `0x8DC000`、280 = `0x87FFFF`、281 = `0x881DDD`。
  - PAL frame 0: ライン 16/17/18 と 329/330/331 に同じコード。
  - 40-bit: ピクチャ 12345、フィールド 1 のビット列と、`read_40bit` の往復。ホワイトフラグの長さが 0.790H ±1 sample。
  - ステータスの X3 全ビット（8" / side 2 / テレテキスト / コピー可）: `0x8DCF00`。X4=8 のハミングは `0xD` なので `0x8DC08D`。

### 4. `disc.rs` — CAV/CLV 機構と Disc Rot・ゴミ・傷

#### 4.1 位置

- `ReadWindow { r0, r1, th0, th1, v, revs }`（m, rad, m/s）。`frame`, `parity` から求める。
- CAV: `r = 0.055 + pitch × frame`（1 フレーム = 1 回転）。`th0 = 2π×(frame + 0.5×parity)`、`th1 = th0 + π`、`v = 2πr×f_rot`。`f_rot = field_rate/2`。
- CLV: `T = 1/frame_rate`、`f0 = frame + 0.5×parity`、`f1 = f0 + 0.5`。
  `r(f) = sqrt(r0² + (pitch × v × T / π) × f)`、`th(f) = 2π×(r(f) − r0)/pitch`。`r0 = 0.055`。`v` は `params.linear_velocity_mps` または自動値。
- `r_end` = 12" 145mm / 8" 96mm。`r(f)` が `r_end` を超えたら `r_end` に clamp（ディスクエンド。リードアウトは出さない）。
- 最大フレーム: CAV `(r_end − r0)/pitch`、CLV `(r_end² − r0²)×π/(pitch×v×T)`。

#### 4.2 欠陥マップ（`Disc::new(p, pal, seed)` で一度だけ生成）

乱数は `Rng::derive(seed, 0x4c44, 0, STREAM_DEFECTS)`。すべてディスク座標（r, θ）。

| 欠陥 | 生成 | 信号への効果 |
|---|---|---|
| ピンホール | `pinholes` 個。r/θ 一様、直径 1–8 µm、透過率 0.3（−10.5 dB） | 短いドロップアウト（スパークル）。プレス起因の常時ノイズ |
| ゴミ | `dust` 個。r/θ 一様、直径 = 対数正規(中央 `dust_size_um`, σ=0.5) を 10µm–3mm に clamp、透過率 0.02（−34 dB） | 直径 / 線速度 の長さのドロップアウト。DOC で前ラインの筋、DOC なしで砂嵐 |
| 傷 | `scratches` 本。中心 r/θ、長さ `scratch_length_mm`、幅 `scratch_width_um`。向きは `scratch_radial` の確率で半径方向、外れれば円周方向、±8° のばらつき。25µm 間隔の点列に展開し、r 範囲は [r0,r_end] に clamp | 円周傷 = 長い連続ドロップアウト、半径傷 = 1 回転ごとに短いドロップアウト。太い傷はサーボを揺らす |
| Disc Rot | `rot_areas` 個。中心 r/θ 一様、半径 `rot_size_mm`、反射率ゲイン `1 − 0.3×severity`。領域内にピンホールを `Poisson(2000 × 面積cm² × severity)` 個、直径 2–20 µm、透過率 0.05 | 領域内の反射率低下（CNR 低下）＋多数の微小ドロップアウト（多色のスパークル）。静的なマップで、再生中に進行はしない |

- ゴミ・ピンホールの長さ: 読み出し半径との差 `dr` に対し弦長 `L = 2×sqrt(R² − dr²)`（|dr| ≥ R ならヒットしない）。`duration = L / v`。
- 傷: 点列のうち読み出し半径帯（`|r_point − r_field| ≤ width/2`）に入る連続区間を 1 イベントにする。区間の θ 幅から `duration = θ幅 × r / v`。
- Rot 領域: 読み出し半径が領域内なら、領域との角度交差の全区間に浅いイベント（ゲイン = 反射率）を出す。ピンホールは上記と同じ。
- 角度の写像: `th0..th1` のスパンが 2π を超えることがある（CLV 外周）。`th_def + 2πk` が `th0..th1` に入る各 k についてイベントを作り、`t = (th − th0)/(th1 − th0)`、`sample = t × field_samples`。フィールド外は clamp、完全に外なら捨てる。
- `Plan { events: Vec<Event>, tbe: Vec<f32>, tbe_peak_us: f32, radius_mm: f32 }`。`Event { start: f32, len: f32, gain: f32, servo: f32 }`（フィールドサンプル座標）。
- 欠陥の `servo`（サーボ揺れ） = `min(2µs×fs, len/2)`。イベントの中心にガウス（σ = max(len, 1 line)）で TBE に足す。

#### 4.3 時間軸誤差（TBE）

- 規格 p-p を半径で補間（4.1 の表）。CLV は一定。`tbe_scale` を掛ける。
- 回転周波数: CAV `f_rot`、CLV `v/(2πr)`。
- フィールド内のライン時刻 `t_l = l/raster_lines × field_duration` に対し
  `shift(t) = 0.5×pk_pk_samples×scale × (sin(2π f_rot t + φ1) + 0.5×sin(4π f_rot t + φ2))/1.3`（正規化係数 1.3 はこの 2 項の最大値）。
  `φ1, φ2` は `seed` から固定。`pk_pk_samples = pk_pk_us×1e-6×fs`。
- 各ラインのシフトに欠陥の `servo` ガウスを足す。`tbe_peak_us = max|shift|/fs×1e6`。
- テスト: CAV 55mm と 145mm で `tbe_peak_us` が表の p-p/2 に近い（±15%）。同じ seed で再現。

#### 4.4 テスト

- `cav_radius_54000` = 141.4mm。
- `clv_radius_end`: 145mm に達するフレーム数が `(0.145²−0.055²)×π/(1.6e-6×11×1001/30000)` ≈ 96,300 の ±1%。
- `dust_at_80mm`: `r=80mm, θ=π/2, 直径 200µm` のゴミを `Disc::with_defects`（`#[cfg(test)]`）で置く。CAV frame 15625（r=80mm）のフィールド 0 で、イベント開始がフィールド中央 ±5 サンプル、長さ 150–230 サンプル（v≈15.1 m/s）。
- `clv_pinhole_hit_once`: CLV で `r=80mm, θ=π/2, 直径 2µm` のピンホールを置き、`r=80mm` を通るフレームを逆算して、その前後 1〜2 フレームにだけイベントが出る（200µm のゴミは半径方向に約 120 フレーム残るので、単発ヒットの確認には使わない）。
- `rot_severity`: severity 0.2 と 0.8 で、120 フィールドのイベント数が後者で多い。
- `deterministic`: 同じ seed で `Plan` が一致、seed を変えると変わる。

### 5. `signal.rs` — FM 記録・再生、エンファシス、DOC、TBC

#### 5.1 プリエンファシス / ディエンファシス

バイリニア変換の 1 次フィルタ。`T = 1/fs`、`K = 2/T`、`t1/t2` は `Spec` の値。

```text
H(s) = (1 + s t1) / (1 + s t2)
s = K (1 − z⁻¹)/(1 + z⁻¹)
b0 = 1 + K t1, b1 = 1 − K t1, a0 = 1 + K t2, a1 = 1 − K t2
y[n] = (b0 x[n] + b1 x[n−1] − a1 y[n−1]) / a0
```

ディエンファシスは t1/t2 を入れ替えた同じ式。**ラインごとに状態をリセット**（既存の `rarvs-ntsc` のテープ経路と同じ扱い）。プリエンファシス後は `[sync − 20, 110]` IRE に clamp。

#### 5.2 PAL パイロット

プリエンファシスの**後**（FM の前）に足す。各ラインの `raster::sync_pulses(s, info.halves, s.sync_end as f32)` のパルスごとに、開始 +0.5 µs から、HSync/Broad は 13.5 周期、Equalizing は 6 周期、3.75 MHz の余弦を同期レベル（`s.ire.sync`）に足す。振幅 p-p = `6/7 × (white − blank)` IRE。プリエンファシス後に足すのは、パイロットが白色クリップで潰れないようにするため。

#### 5.3 FM

`rarvs_tape::{FmChannel, FmConfig}` をそのまま使う（既存コードは変更しない）。`FmConfig`:

- `fs = s.fs`、`f_sync_hz` / `f_white_hz` は `Spec`、`levels = s.ire`。
- `channel_bw_hz = white + response`（NTSC 9.314+4.2=13.5MHz、PAL 7.9+5.0=12.9MHz）。FmChannel 内部で `0.45×fs2` に clamp される（NTSC 12.88MHz）。この上限は既知の近似。
- `luma_bw_hz = response_mhz`（0 なら 4.2/5.0）。
- `noise = 10^(−cnr_db/20)`。
- `color_under_hz = 0`、`color_under_level = 0`、`mag = MagneticTransfer::new(MagneticModel::Linear, 1.0)`、`writing_speed = 1.0`、`extra_spacing = 0`、`ja_oversample = 2`。
- ラインごとに `process_line(pre_line, &[], &[], 1.0, 0.0, &drops, &mut rng, &mut demod_line)`。
- 欠陥のゲイン → FmChannel のスペーシング深さ `d = −ln(gain)/(TAU × f_blank)`（`writing_speed=1`）。イベントをライン単位の `(start, end, d)` に分割・統合し、重なる区間は最大の `d` を採る。この変換は周波数依存の損失になるが、LD の遮蔽を「RF 低下 → FM 閾値雑音」として見せるための近似（コメントに明記）。
- 乱数はラインごとに `Rng::derive(seed, field.index, line, STREAM_FM)`。

#### 5.4 再生側

1. FM 復調後、ラインごとにディエンファシス。
2. DOC: `Plan.events` のうち `−20log10(gain) ≥ doc_threshold_db` の区間を、`doc` が有効なら 1H 前のラインの同じサンプル区間で置換（前ラインがなければそのまま）。`doc` が無効なら復調ノイズを残す。検出数を `doc_events` に数える。
3. TBE: `Plan.tbe` のラインごとのシフトを `rarvs_core::filter::fractional_shift(line, dst, shift, s.ire.blank)` で適用。フィールド全体を一度コピーしてから書く。
4. TBC: `channel.tbc` なら `rarvs_fx::Tbc::new(s)` を保持し、`TbcParams { enabled: true, window_samples: tbc_window_us×1e-6×fs, gate_samples: 8.0, reacquire_lines: 3, residual_samples: 0.05, bits: 8, regenerate_sync: true, ..Default::default() }` で `process(&mut field, &params, seed)`。
5. 受像機: `rarvs_composite::decoder::Decoder::decode_field(&field, &self.receiver, false, &mut rgba)`。

#### 5.5 テスト

- `clean_flat_field`: 50 IRE 相当の一様な composite field、欠陥なし、cnr 60 dB → 復調後の有効領域の平均誤差 < 2 IRE、シンクが検出できる。
- `noise_scales_with_cnr`: cnr 20 dB と 50 dB で復調出力の rms 誤差が単調に減る。
- `doc_replaces_line`: 1 ライン全体のイベント（gain 0.01）を `Plan` に直接入れ、doc on で該当区間が前ラインと一致（±1 IRE）、doc off で RMS > 10 IRE。
- `pal_pilot_amplitude`: `add_pilot` 後の同期区間で 3.75 MHz の振幅が 6/7×span の ±10%。
- `tbc_reduces_tbe`: tbe_scale=1、tbc off で `find_sync_edge` のばらつきが ~5 µs、tbc on で < 1 sample。

### 6. `sim.rs` — `LdSim`

API（`DvdSim`/`VcdSim` に合わせる）:

```rust
pub struct LdFormat { /* 上記 */ }
pub struct LdStats { pub cav_picture: u32, pub clv_hours: u8, pub clv_minutes: u8,
                     pub clv_seconds: u8, pub clv_frame: u8, pub chapter: u8,
                     pub frame: u64, pub radius_mm: f32, pub dropouts: u32,
                     pub doc_events: u32, pub tbe_peak_us: f32 }
pub struct LdSim { /* field, decoder, receiver, disc, tbc, ... */ }
impl LdSim {
    pub fn new(format: LdFormat) -> Self;
    pub fn set_decoder_params(&mut self, dec: &DecoderParams);
    pub fn process(&mut self, input: &VideoFrame, parity: u8, frame: u64,
                   p: &LdParams, seed: u64) -> &VideoFrame;
    pub fn composite(&self) -> &Field;   // スコープ表示用
    pub fn stats(&self) -> LdStats;
}
```

`process` の順序（各フィールド）:

1. `input` の大きさを `format.image_size()` と assert。`field.set_index(2×frame + parity)`。
2. `encode_field_full(input, &mut field, &EncoderParams::default(), &SignalParams::default(), &vbi_off, seed)`（`vbi_off = VbiParams { enabled: false, ..Default::default() }`）。
3. `vbi::write_field(s, &mut field, frame, parity, &p.disc)`。
4. ラインごとにプリエンファシス → PAL ならパイロット。
5. `let plan = self.disc.plan(frame, parity, p);`
6. ラインごとに FM（欠陥の drops）→ ディエンファシス。
7. DOC、TBE、TBC。
8. 受像機で `rgba` に復号し、RGB `VideoFrame`（0..1）へ変換して返す。
9. `stats` を更新: CAV ピクチャ = `start_picture + frame`（0..79999/99999 で飽和）または CLV の `time_code`、チャプタ、半径、イベント数、DOC 数、TBE ピーク。

- `EncoderParams`/`SignalParams` は既存の `Default`（DVD の `Connection` と同じ）。受像機は `p.decoder` を `set_decoder_params` で反映。
- `LdSim` はディスクを `LdParams.disc`/`defects` と `seed` から一度だけ作る。変更時はエンジンが作り直す。
- 音声は作らない。`LdAudioMode`/`cx` はステータスコードにだけ反映する。

テスト:

- `cav_picture_advance`: frame 0/1 で `cav_picture` が 1 / 2。
- `clv_time_30_frames`: frame 30 で `clv_seconds=1`, `clv_frame=0`。
- `pal_clean`: PAL format で 2 フィールド処理し、出力が `922×576`、`stats.radius_mm` が 55 付近、`tbe_peak_us > 0`。
- `defects_visible`: `dust=2000`, `rot_areas=1`, `rot_severity=1`, `pinholes=2000` で最大 120 フィールド処理し、`dropouts > 0` のフィールドが 1 つ以上、クリーン時と出力が異なる（同じ seed）。
- `doc_and_tbc_toggles`: doc/tbc の on/off で `doc_events` と `tbe_peak_us` が期待どおり。

### 7. GUI / エンジン統合

1. `src-tauri/src/engine.rs`
   - 状態: `ld_on`, `ld_sim: Option<LdSim>`, `ld_input`, `ld_rgba`, `ld_field`, `ld_ms`, `ld_stats`, `ld_key = (LdParams, seed)`。`LdSim::process` は RGB `&VideoFrame` を返すので、DVD と同じ `video_to_rgba` で `ld_rgba` に写してから CRT に渡す。
   - params 変更時: `ld_key` が変わったら `ld_sim = None; ld_field = 0;`（既存の DVD/VCD の reset と同じ）。テレビ方式 (または MUSE/W-VHS の有無) が変わった分岐でも `ld_sim = None; ld_field = 0;` を追加する。
   - 優先順: `let ld = ld_on && !muse_on; let dvd = dvd_on && !muse_on && !ld; let vcd = ... && !ld && !dvd;`
   - live branch: `LdSim::new(LdFormat { active_width: w, frame_lines: h, field_rate_num: ..., pal: tv.is_pal() })`、`set_decoder_params(&p.decoder)`、`sim.process(rgb, parity, frame_no, &p.ld, p.seed)`、`video_to_rgba`。
   - `Stats` に `ld: bool`, `ld_label: String`, `ld_dropouts: u32` を追加。`ld` のとき `encode_ms = ld_ms`、他は 0。`ld_label` は CAV なら `CAV #{picture}`、CLV なら `CLV {h}:{m:02}:{s:02}`。
   - スコープ: `if ld { push ScopeField::from_field(frame_id, ld_sim.composite()) } else if !dvd && !vcd { ...pipeline.composite() }`。
   - export: `export_ld` を `export_vcd` と同じ形で追加（`LdSim` → CRT → Recorder）。`run_export` の dispatch は `muse` → `ld` → `dvd` → `vcd`。
   - `export_raw`: LD を「raw 非対応」に追加。メッセージは既存の DVD/VCD と同じ形式。
   - `switching_ld_uses_ld_path` テスト: `p.ld.enabled = true` → `st.ld`、`st.error == None`、サイズ 754×480、`ld_label` が空でない。PAL 版も `922×576` で 1 本。
   - `default_params` は `Params::default()` なので追加作業なし。`save_preset` も serde で通る。
2. `src/lib/params.ts`
   - `Params` に `ld: { enabled; disc: {...}; channel: {...}; defects: {...} }` を追加（Rust と同じ名前・型）。
   - `groups` に「LaserDisc (LD)」を DVD の後ろに追加。コントロールは上表の全 path。`disc.disc_type` は select（`cav`/`clv`）、`disc.size` は select（`12_inch`/`8_inch`）、`disc.side` は select（`side_1`/`side_2`）、`audio_mode` は select（`stereo`/`mono`/`bilingual`/`ch1_mono_dump`）。
   - `activeWhen`: `"ld."` → `p.ld.enabled`; `"ld.disc.linear_velocity_mps"` → `clv`; `"ld.disc.start_picture"` → `cav`; `"ld.channel.tbc_window_us"` → `p.ld.channel.tbc`; `"ld.channel.doc_threshold_db"` → `doc`; `"ld.defects.rot_size_mm"`/`"ld.defects.rot_severity"` → `rot_areas > 0`; `"ld.defects.dust_size_um"` → `dust > 0`; `"ld.defects.scratch_*"` → `scratches > 0`。
   - `ignoreGroup` に `"ld.enabled"`。
   - `help` に全 path の日本語説明を追加（下記の文言方針）。
   - `r()` の範囲は次のとおり: `track_pitch_um` 1.4–2.0、`linear_velocity_mps` 0–12、`start_picture` 1–79999、`chapter` 0–79、`cnr_db` 10–60、`response_mhz` 0–6、`tbe_scale` 0–2、`tbc_window_us` 0–30、`doc_threshold_db` 0–40、`pinholes` 0–5000、`dust` 0–5000、`dust_size_um` 10–3000、`scratches` 0–50、`scratch_length_mm` 1–50、`scratch_width_um` 5–200、`scratch_radial` 0–1、`rot_areas` 0–8、`rot_size_mm` 2–30、`rot_severity` 0–1。
3. `src/routes/+page.svelte`
   - `Stats` 型に `ld`, `ld_label`, `ld_dropouts` を追加。
   - ステータス行: `{#if stats.ld}<span title=...>LaserDisc ({stats.ld_label}) · {stats.ld_dropouts} dropouts</span>{/if}`。MUSE の joined list と perf summary の codec label にも `ld` を追加。
   - export の suffix: `ld ? "_ld.mp4"` を `wvhs` の後、`dvd` の前に追加。LD のときは raw フィルタを出さない（`filters: ld && !muse ? [mp4] : ...`）。
4. i18n
   - `src/lib/i18n/en.ts`: group "LaserDisc (LD)"、note、全 path の label、`disc_type`/`size`/`side`/`audio_mode` の options（`12_inch`/`8_inch`、`side_1`/`side_2`）、units（`µm`, `m/s`, `dB`, `mm`, `個/面`, `本/面`, `箇所/面`, `µs`）。
   - `src/lib/i18n/en-help-1.ts`: 全 path の英語 help（`dvd`/`vcd`/`wvhs` の隣）。内容は「何を再現するか」「値の意味」「DOC/TBC の差」「ロット/ゴミ/傷の見え方」。
   - `src/lib/i18n/en-chrome.ts`: `status.ld`, `status.ld.title`, `status.ld.dropouts`。
   - 既存の DVD/VCD help の優先順位の文に LaserDisc を追加（日英）。
5. ドキュメント
   - `README.md` / `README.en.md`: 「### LaserDisc (LD)」を W-VHS の前後に追加。CAV/CLV、IEC 出典、FM/プリエンファシス、24/40-bit コード、ロット/ゴミ/傷、TBC/DOC、NTSC/PAL、音声なし、GPL 非依存を 1 段落で。
   - `docs/crate-architecture.md`: `rarvs-ld` の行と依存方向（`rarvs-ld → rarvs-composite, rarvs-tape, rarvs-fx`）を追加。
   - `site/index.html` と `site/en/index.html`: 方式カードに `LaserDisc (LD)` を追加（既存の `status status-proto` クラス、実装あり / Implemented）。パイプライン注記に LD を追加。
   - GUI のグループ note（日英）: 「CAV/CLV のディスク機構 → ビデオ FM → 受像機。Disc Rot・ゴミ・傷はディスク座標の固定欠陥として再現。音声は作らない。送信側は工場録音相当の既定値を使い、GUI のエンコーダ設定は掛からない。MUSE / W-VHS が有効なときはそちらが優先」。

## Critical files & anchors

- `crates/rarvs-tape/src/tape/fm.rs`: `FmConfig`（~L538）と `FmChannel::process_line`（~L646）。**変更しない**。LD はこの FM 記録・復調を再利用する。
- `crates/rarvs-composite/src/encoder.rs`: `encode_field_full`（L71）、`decoder.rs`: `Decoder::decode_field`（L248）。LD のプレイヤー接続はこの公開 API を使う。
- `crates/rarvs-fx/src/tbc.rs`: `Tbc::process`（L61）と `rarvs-fx/src/params.rs` の `TbcParams`。LD の TBC に再利用。
- `src-tauri/src/engine.rs`: live loop の DVD/VCD 分岐（~L1325）、export dispatch（~L580）、scope（~L1460）、`Stats`（L222）。LD の分岐・出力・統計をここに足す。
- `src/lib/params.ts`: `Params`（L24–433）、`groups`（L434）、`help`（L1206）、`activeWhen`（L1815）、`ignoreGroup`（L1985）。LD の型・UI・説明・有効条件をここに足す。

## Verification

前提: リポジトリ root、Rust/Node/ffmpeg は既存の開発環境。GPL ツールは不要。

1. `cargo check --workspace --all-targets` — 新クレート・ntsc・GUI の型が通る。
2. `cargo test -p rarvs-ld` — 上記の format/vbi/disc/signal/sim テスト。期待:
   - CAV frame 0 のコードが `8DC000 / F00001 / 881DDD`。
   - CLV frame 0 が `8AE000 / F0DD00 / 87FFFF`。
   - CAV 54000 フレームで半径 141.4mm。
   - 80mm のゴミが frame 15625 のフィールド中央に 150–230 サンプルのイベント。
   - doc on でイベント区間が前ラインと一致、off で RMS > 10 IRE。
   - TBC on でシンク残差 < 1 sample、off で ~5 µs。
   - PAL の 3.75MHz パイロット振幅が 6/7×span の ±10%。
3. `cargo test -p rarvs-ntsc --lib` — `Params` の serde 往復に `ld` が含まれる。
4. `cargo test -p rarvs-gui switching_ld -- --nocapture` — ライブで LD 経路に入り、`st.ld`、`st.error == None`、`ld_label` が非空、サイズ 754×480。PAL 版は 922×576。
5. `npm run check && npm run build` — 型・Svelte ビルド。
6. i18n の機械監査（`skill://rarvs-svelte-tauri-i18n` の手順）:
   - `help` の全 path が `en-help-*.ts` に存在（欠落 0）。
   - `groups`/labels/options/units が `en.ts` に存在（欠落 0）。
   - `t("key"` が `en-chrome.ts` に存在（欠落 0）。
7. GUI の実機スモーク（`skill://rarvs-tauri-gui-params-smoke` の手順）:
   - `npm run dev -- --host 127.0.0.1 --port 1420`、`cargo build -p rarvs-gui`、`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` で起動。
   - CDP で RARVS ターゲットに接続し、`__TAURI_INTERNALS__` と `details.length > 0` を確認。
   - 「LaserDisc (LD)」を実 DOM クリックで開き、ラベル・説明・単位が出る。`ld.enabled` をオンにし、ステータスが `LaserDisc (CAV #1)` などに変わる。
   - `dust=500`, `rot_areas=2`, `rot_severity=0.8` にしてスクリーンショット。エラーが出ない。PAL に切り替えて 922×576 で動く。
   - 後片付け（exe kill、dev service stop、スクリーンショット削除）。

## Assumptions & contingencies

- **プログラム領域のみ**。リードイン/アウト、シーク、スチル、音声は実装しない。必要になったら `LdParams.area` と固定コードを追加する。
- 入力映像を番組そのものとして扱い、`frame` の経過でディスク位置を進める。`start_picture` は CAV のコード番号だけを変え、物理位置は常に半径 55mm（番組開始）から始める。途中のピクチャから再生するシークは実装しない。
- LD の送信側は工場録音相当として `EncoderParams::default()` と `SignalParams::default()` を使う（DVD の `Connection` と同じ）。GUI の「エンコーダ」「信号劣化」は LD 経路では掛からない。受像機側は `p.decoder` をそのまま使う。
- **群遅延プリディストーションは省略**（プレイヤーの再生フィルタとの対で理想的に等化されるものとして扱う）。色ずれが問題になったら、IEC の群遅延曲線から all-pass FIR を作って追加する。
- **FmChannel の 2 倍オーバーサンプル（NTSC 28.6 MHz）** を使う。クリーンな平坦信号で誤差が 3 IRE を超える、または復調が不安定なら、`FmConfig` に `oversample: usize`（既定 2）を追加し、LD だけ 4 倍（57.2 MHz）にする。既存の呼び出しは 2 のままで挙動を変えない。
- 欠陥の減衰は FmChannel のスペーシング損失で近似する（周波数依存が付く）。見え方が不自然なら、`FmChannel` にサンプル単位のゲイン包絡線を受け取る新メソッドを追加する（既存の `process_line` は変更しない）。
- PAL パイロットで受像機の同期が外れる場合、復調後に 3.75 MHz ノッチ（プレイヤーのパイロットキャンセル相当）を入れる。まずパイロットありでテストし、安定しなければ `channel.pilot_cancel` を既定オンで追加する。
- CLV の秒は実時間（29.97/25）から求める。IEC 60857 Amd 2 §10.1.10 の補正則を厳密に再現する必要が出た場合は、原文を確認して `time_code` を差し替える（テストは frame 30 の秒 1 のみ）。
- ディスクエンドは半径を `r_end` に clamp し、コードは進み続ける（リードアウトは出さない）。リードアウトが必要なら `frame` が最大を超えたら lead-out コードへ切り替える。
- `disc.size` は `12_inch` / `8_inch` の enum。PAL 8" も同じ 96mm を使う。
- これらはユーザーが後から変更できる前提。実装中に上の「もし〜なら」が起きた場合は、書いた代替をそのまま採る（会話に戻らない）。
