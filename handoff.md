# RARVS クレート移行ハンドオフ

最終更新: 2026-11-30
対象: `C:\Users\y2k34\remote\python\py\cv2\vhspy_next`
正本の設計メモ: `docs/crate-architecture.md`

`rarvs-composite` の抽出はコミット済み: `f5406cf Move composite codec into rarvs-composite parent crate`。
`handoff.md` 自体は作業メモなので未追跡のままにしている。

---

## 1. 現在のクレート構成

| クレート | 責務 | 状態 |
| --- | --- | --- |
| `rarvs-core` | filter / SIMD / RNG / timing / raster / sync / dct / font / config / 画像フレーム型 | 実装済み。timing と raster は低レベル共有部品としてここに残す |
| `rarvs-composite` | `Field` / `YiqFrame`、コンポジット encoder/decoder、受像機、component、OSD、VBI、teletext、rawout、pattern、clock、NR、white point、GPU ホストとシェーダー、コーデック用パラメータ | **親クレート**。`rarvs-ntsc` と `rarvs-pal` はここに依存する |
| `rarvs-ntsc` | NTSC/VHS 製品パイプライン。テープ (`TapeSim`)、`Params` の集約、入力調整、`Pipeline`、CLI | 実装済み。コンポジット本体は `rarvs-composite` |
| `rarvs-pal` | PAL の GPU シェーダー (`shaders/pal.slang`) と PAL 向け再エクスポート | `rarvs-composite` に依存。PAL の CPU 色処理は親の共有コーデックが使うため `rarvs-composite` 側 |
| `rarvs-tubecam` | 撮像管カメラ CPU/GPU | 実装済み |
| `rarvs-dv` | DV / Digital8 25 Mbps モデル | 実装済み |
| `rarvs-fx` | RF / TBC / デジタルキャプチャ / インターレース解除 / 音声 | 実装済み。`Field` を `rarvs-composite` から使う |
| `rarvs-magnetic-core` | tanh / Jiles–Atherton、媒体モデル | 実装済み |
| `rarvs-tape` | `FmChannel`、ヘッド損失、ドロップアウト | 実装済み |
| `rarvs-wvhs` | W-VHS HD TCI、2 トラック、CAL/TBC | 実装済み。ntsc 非依存 |
| `rarvs-cc` | EIA/CEA-608 字幕 | 実装済み。VBI 接続は composite |
| `rarvs-jtes` | JTES データ・符号・波形・受信 | 実装済み。VBI 接続は composite |
| `rarvs-muse` | MUSE CPU/GPU (`gpu` feature) | 実装済み |
| `rarvs-ffi` | レンダーホスト向け C ABI | 実装済み |
| `rarvs-gui` | Tauri バックエンド (`src-tauri`) | `rarvs-composite` / `rarvs-ntsc` / `rarvs-fx` / `rarvs-muse` / `rarvs-wvhs` に依存 |

### 依存方向

```text
rarvs-core
  ├── rarvs-magnetic-core
  ├── rarvs-cc
  ├── rarvs-jtes
  ├── rarvs-dv
  ├── rarvs-tubecam
  ├── rarvs-composite ── rarvs-cc, rarvs-jtes
  │     ├── rarvs-ntsc ── rarvs-tape ── rarvs-magnetic-core
  │     │        └────── rarvs-fx, rarvs-dv, rarvs-tubecam
  │     └── rarvs-pal
  ├── rarvs-muse
  └── rarvs-ntsc (composite / fx / dv / tubecam も直接)

rarvs-wvhs ── rarvs-tape ── rarvs-magnetic-core
     └────── rarvs-core

rarvs-gui ── rarvs-composite, rarvs-ntsc, rarvs-fx, rarvs-pal,
             rarvs-muse, rarvs-wvhs
```

- `rarvs-composite` は製品パイプラインに依存しない。
- `rarvs-ntsc` は `rarvs-pal` に依存しない。
- `rarvs-fx` は `rarvs-composite::field::Field` を共有する。

---

## 2. 移行手順と現在地

1. 共有 DSP を `rarvs-core` へ — 完了
2. `rarvs-magnetic-core` と `rarvs-tape` の抽出 — 完了
3. W-VHS を `rarvs-wvhs` へ分離 — 完了
4. コンポジット GPU と MUSE CPU/GPU の統合 — 完了
5. 共有画像型と撮像管カメラを `rarvs-tubecam` へ — 完了
6. **PAL の分離 (A: `rarvs-composite` を親クレートにする)** — 完了
   - `Field` / `YiqFrame`、encoder/decoder/component/OSD/VBI/teletext/rawout/pattern、GPU ホスト、
     シェーダー、生成物を `rarvs-composite` へ移動
   - コーデック用パラメータ (`EncoderParams`, `DecoderParams`, `SignalParams`, `VbiParams`,
     `OsdParams`, `ClockParams`, `ReceiverClocks`, `WhitePoint`、`ChromaSampling` など) を
     `rarvs_composite::params` へ移動。`rarvs_ntsc::params` は再エクスポートし JSON 形状は不変
   - PAL の CPU 色処理・バースト・アイデントは `rarvs_composite::pal` へ移動
     (共有 encoder/decoder/OSD が直接呼ぶため、親側に置く)
   - `rarvs-pal` は PAL の Slang モジュールと PAL 向け再エクスポートのみ
   - `rarvs-ntsc` → `rarvs-pal` の辺を削除
7. DV・字幕・効果 — 完了
   - `rarvs-dv`, `rarvs-cc`, `rarvs-fx` (RF/TBC/capture/deinterlace/audio) を抽出済み
   - OSD は `rarvs-composite` が所有

---

## 3. このセッションの変更 (`rarvs-composite` 抽出)

- 新規 `crates/rarvs-composite`
  - `frame` / `field`、`encoder` / `decoder` / `component`、`clock` / `nr` / `whitepoint`、
    `vbi` / `teletext`、`osd`、`pattern`、`rawout`、`gpu`、`pal`、`params`
  - `shaders/`、`generated/`、`scripts/build-shaders.ps1`、`fonts/vcr-jp.ttf`
  - `gpu` feature は `wgpu` / `pollster` / `bytemuck` を任意依存にする
- `rarvs-ntsc`
  - `adjust` / `params` / `pipeline` / `tape` / `bin` / examples / tests のみ
  - `gpu` feature は `rarvs-composite/gpu` と `rarvs-tubecam/gpu` へ委譲
  - `rawout` の回帰テストは Pipeline と組み合わせるため `src/rawout_tests.rs` へ移動
- パラメータ
  - `rarvs_composite::params` がコーデック側の型を所有
  - `rarvs_ntsc::params` は集約型 `Params` と tape/input/MUSE/W-VHS などの型を持ち、
    コーデック型を再エクスポート
- GUI / FFI / examples / tests
  - `rarvs_ntsc::{frame,pattern,rawout,osd,gpu,decoder,encoder,...}` を `rarvs_composite` へ更新
  - `rarvs-gui` に `rarvs-composite` 依存を追加
  - `rarvs-ntsc` の examples/tests は composite の GPU API と `bytemuck` を使う
- シェーダー生成
  - 生成スクリプトとソース/生成物のパスを `crates/rarvs-composite/...` に更新
  - 生成物のバナーも更新。シェーダーコード自体は変更していない
  - Unity の `cam*.compute` は生成元が `rarvs-tubecam` なのでバナーをそちらへ修正
- ドキュメント
  - `docs/crate-architecture.md`, `README.md`, `docs/jtes-implementation-plan.md`,
    `integrations/unity/README.md`, `VhsGpuComposite.cs`, `VhsGpuCamera.cs` を更新

---

## 4. 検証結果

```powershell
cargo check --workspace --all-targets
# Finished（警告なし）

cargo test -p rarvs-composite
# 22 passed（clock / osd / vbi / teletext / whitepoint / pal）

cargo test -p rarvs-ntsc --lib
# 38 passed（パイプライン・テープ・受像機・PAL・字幕・文字放送ほか）

cargo test -p rarvs-ntsc --test golden
# 9 passed（target/golden とバイト一致。NTSC/PAL、tape/RF/TBC/capture/OSD を含む）
```

- `gpu_compare` は移行前から失敗している既知の別件。触らない。
- 生成物は **slangc 2026.22** で作られている。再生成するときは同じバージョンを使う。
  2026.23 だとコード生成差で GPU 出力がわずかに変わる。

---

## 5. 次の作業

### 5.1 製品パイプラインの形式別化 (任意・次の設計判断)

現状は `rarvs-ntsc::Pipeline` が `Params.standard` で NTSC/PAL の両方を回す。
`rarvs-composite` が親になったので、次は次のどちらかを選ぶ。

- **A1: 現状維持** — 共有パイプラインが両方式を回す。シンプルで、JSON/ABI もそのまま
- **A2: 形式別パイプライン** — `Pipeline` を `PalModel` でジェネリック化し、
  `rarvs-ntsc` と `rarvs-pal` がそれぞれ実装を供給、GUI が選ぶ。
  真の兄弟分離になるが、GUI のパイプライン保持と NTSC 側テストの PAL 使用を整理する必要がある

### 5.2 その他

- `gpu_compare` の修正 (移行とは別件)
- このセッションの変更はコミット済み (`f5406cf`)。次回は形式別パイプラインの判断から
- Unity の `rarvs_ffi.dll` は前回のセッションで再ビルド済み。今回の変更は ABI に影響しない
- `cargo test -p rarvs-ntsc --release` など重いテストは必要になったときだけ

---

## 6. 触る際の制約

- **公開 JSON パラメータの形**は変えない。`Params` の serde 表現は GUI のプリセットと Unity の JSON 資産の契約
- **C ABI のシンボル名**は変えない (`vhs_processor_new` など)。DLL 名は `rarvs_ffi`
- **Unity / Blender の契約** (`DllImport` 名、シェーダー名 `vhsPrepare` など、`.compute` のファイル名) は変えない
- **生成シェーダー名**は変えない。`crates/rarvs-composite/scripts/build-shaders.ps1` の `$modules` / `$kernels` が正
- `rarvs-ntsc` は `rarvs_core::{filter, rng, simd}` と `timing` / `raster` を再エクスポートしている。
  これは既存コードの移行を小さくする意図的なファサード
- `rarvs-ntsc/src/params.rs` は集約型 `Params` を持ち、コーデック型は `rarvs_composite::params` から再エクスポートする
- `Field` は `rarvs_composite::field::Field` が所有者で、`rarvs_composite::frame::Field` からも使える
- `rarvs-pal` の CPU 色処理は `rarvs_composite::pal` の再エクスポート。GPU 側は `crates/rarvs-pal/shaders/pal.slang`

---

## 7. よく使うコマンド

```powershell
cargo check --workspace --all-targets

cargo test -p rarvs-composite
cargo test -p rarvs-ntsc --lib
cargo test -p rarvs-ntsc --test golden
cargo test -p rarvs-fx

# シェーダー再生成 (2026.22)
$env:SLANGC = 'C:\path\to\slangc-2026.22\bin\slangc.exe'
powershell -NoProfile -ExecutionPolicy Bypass -File crates/rarvs-composite/scripts/build-shaders.ps1

# GPU の参照データと再生
cargo run -p rarvs-ntsc --example gpu_dump_reference -- .tmp/ref ntsc
cargo run -p rarvs-ntsc --example gpu_replay -- .tmp/ref/pattern.bin 754 480 4 .tmp/out.bin ntsc
```

---

## 8. 主要な変更ファイル

- `Cargo.toml`, `Cargo.lock`
- `crates/rarvs-composite/`（新規）
  - `Cargo.toml`, `src/lib.rs`
  - `src/{field,frame,encoder,decoder,component,clock,nr,whitepoint,vbi,teletext,pattern,rawout,pal,params}.rs`
  - `src/osd/`, `src/gpu/`
  - `shaders/`, `generated/`, `scripts/build-shaders.ps1`, `fonts/`
- `crates/rarvs-core/src/{lib,timing}.rs`（`field` を composite へ移動）
- `crates/rarvs-fx/{Cargo.toml,src/lib.rs,src/rf.rs,src/tbc.rs}`
- `crates/rarvs-ntsc/`
  - `Cargo.toml`
  - `src/{lib,params,pipeline,adjust}.rs`, `src/tape/mod.rs`, `src/rawout_tests.rs`
  - `src/bin/vhs-decode.rs`
  - `examples/*`, `tests/*`
- `crates/rarvs-pal/{Cargo.toml,src/lib.rs}`
- `src-tauri/Cargo.toml`, `src-tauri/src/*.rs`
- `integrations/unity/README.md`, `Runtime/VhsGpuComposite.cs`, `Runtime/VhsGpuCamera.cs`,
  `Resources/RarvsComposite/*.compute`（バナー）
- `docs/crate-architecture.md`, `README.md`, `docs/jtes-implementation-plan.md`
