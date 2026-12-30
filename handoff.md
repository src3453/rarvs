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
| `rarvs-composite` | `Field` / `YiqFrame`、コンポジット encoder/decoder、受像機、component、OSD の差し込み、VBI、teletext、rawout、pattern、clock、NR、white point、GPU ホストとシェーダー、コーデック用パラメータ | **親クレート**。`rarvs-ntsc` と `rarvs-pal` はここに依存する |
| `rarvs-ntsc` | NTSC/VHS 製品パイプライン。テープ (`TapeSim`)、`Params` の集約、入力調整、`Pipeline`、CLI | 実装済み。コンポジット本体は `rarvs-composite` |
| `rarvs-pal` | PAL の GPU シェーダー (`shaders/pal.slang`) と PAL 向け再エクスポート | `rarvs-composite` に依存。PAL の CPU 色処理は親の共有コーデックが使うため `rarvs-composite` 側 |
| `rarvs-tubecam` | 撮像管カメラ CPU/GPU | 実装済み |
| `rarvs-dv` | DV / Digital8 25 Mbps モデル | 実装済み |
| `rarvs-mpeg2` | MPEG-2 の I/P/B 符号化・復号 (フレーム/フィールド動き補償) | 実装済み。`rarvs-core` に依存 |
| `rarvs-mpeg1` | MPEG-1 の I/P/B 符号化・復号 (半画素フレーム動き補償) | 実装済み。`rarvs-mpeg2` の共通 VLC と型を利用 |
| `rarvs-vcd` | Video CD 2.0 の MPEG-1 System 多重化、XA Form 2 セクター、ディスク誤り、プレイヤー出力 | 実装済み。`rarvs-mpeg1` に依存。音声は透過 |
| `rarvs-dvdvideo` | DVD-Video の MPEG-2/MPEG-1 符号化・復号、ディスク誤り、プレイヤー接続 (Composite / S-Video / Component / Direct) | 実装済み。`rarvs-composite` / `rarvs-mpeg2` / `rarvs-mpeg1` に依存 |
| `rarvs-fx` | RF / TBC / デジタルキャプチャ / インターレース解除 / 音声 | 実装済み。`Field` を `rarvs-composite` から使う |
| `rarvs-magnetic-core` | tanh / Jiles–Atherton、媒体モデル | 実装済み |
| `rarvs-fm-core` | FM の記録・伝送路・検波 (`FmChannel`、包絡線、CED の変調・弁別)、ヘッド損失 | 実装済み |
| `rarvs-tape` | ドロップアウト、補償、トラッキング、デッキの走行 | 実装済み |
| `rarvs-wvhs` | W-VHS HD TCI、2 トラック、CAL/TBC | 実装済み。ntsc 非依存 |
| `rarvs-cc` | EIA/CEA-608 字幕 | 実装済み。VBI 接続は composite |
| `rarvs-jtes` | JTES データ・符号・波形・受信 | 実装済み。VBI 接続は composite |
| `rarvs-muse` | MUSE CPU/GPU (`gpu` feature) | 実装済み |
| `rarvs-ffi` | レンダーホスト向け C ABI | 実装済み |
| `rarvs-gui` | Tauri バックエンド (`src-tauri`) | `rarvs-composite` / `rarvs-ntsc` / `rarvs-fx` / `rarvs-dvdvideo` / `rarvs-muse` / `rarvs-wvhs` に依存 |

### 依存方向

```text
rarvs-core
  ├── rarvs-magnetic-core
  ├── rarvs-cc
  ├── rarvs-jtes
  ├── rarvs-dv
  ├── rarvs-mpeg2
  │     └── rarvs-mpeg1
  ├── rarvs-dvdvideo ── rarvs-composite, rarvs-mpeg2, rarvs-mpeg1
  ├── rarvs-vcd ── rarvs-mpeg1
  ├── rarvs-tubecam
  ├── rarvs-osd ── rarvs-jtes
  ├── rarvs-composite ── rarvs-cc, rarvs-jtes, rarvs-osd
  │     ├── rarvs-ntsc ── rarvs-tape ── rarvs-fm-core ── rarvs-magnetic-core
  │     │        └────── rarvs-fx, rarvs-dv, rarvs-tubecam
  │     └── rarvs-pal
  ├── rarvs-muse
  └── rarvs-ntsc (composite / fx / dv / tubecam も直接)

rarvs-wvhs ── rarvs-fm-core ── rarvs-magnetic-core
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
   - OSD は `rarvs-osd` が所有。コンポジット信号への差し込みだけ `rarvs-composite` に置く
   - OSD のページの切り替えは `Director` が決める ([docs/osd-pages.md](docs/osd-pages.md))。アプリでは Pipeline と `RouteOsd` が 1 つを共有する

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

---

## 9. DVD-Video の最適化 (2026-11-30)

`rarvs-dvdvideo` は未追跡のまま (この作業も未コミット)。

### CPU 側 (既定の経路)

- プレイヤーの RGB 出力は同じ復号フレームでは両フィールドで同じ。`DvdSim` が `player_out` と条件
  (`dac_bits` / `chroma_interpolation` / Direct か) を覚え、フレームごとに 1 回だけ作る
- `player::write` / `resample_h` / `rgba_to_video` / `video_to_yuv` を rayon で行並列化
- `Encoder::motion_vectors` を追加し、動き探索を行並列化 (`push_with_vectors`)。GPU 版もこの API を使う
- 実測 (このマシン、16 スレッド): Direct 約 24 → 4.9 ms/field、Composite 約 29 → 9.2 ms/field
- 1 スレッド (`RAYON_NUM_THREADS=1`): Direct 19.5 ms、Composite 28.4 ms

### GPU 側 (`gpu` feature、既定オフ)

- `shaders/dvdvideo.slang` → `generated/dvdvideo.wgsl` + `generated/hlsl/*.hlsl`
  (`scripts/build-shaders.ps1`、slangc 2026.23)
- カーネル: `dvdY` / `dvdChroma` (RGB→4:2:0)、`dvdPlayer` (DAC + 色差アップサンプリング)、
  `dvdSad` (動き探索。CPU と同じ候補順なのでベクトルは完全一致)
- `src/gpu/mod.rs` の `GpuDvd` を `DvdSim::with_gpu(&rarvs_composite::GpuContext)` で付ける
- `tests/gpu_compare.rs`: Direct は同値、Composite / SVideo / Component は最大 1 LSB
- `examples/gpu_bench.rs`: CPU / GPU の ms/field
- パラメータ `dvd.gpu` と GUI のチェックボックス、ステータス表示 `DVD-Video (GPU)`
  - 既存 JSON はそのまま読める (加算のみ、`#[serde(default)]` で false)
- アナログ接続は CPU のまま (`rarvs-ntsc` の `gpu_compare` は移行前から失敗している既知の別件なので触らない)
- 16 スレッドでは GPU の読み戻しが重く CPU より 1〜2 ms/field 遅い。1 スレッドでは 1.8〜3.1 倍速い

### 次にやるなら

- 符号化・復号の DCT/IDCT を GPU に移す (レベルの読み戻しが必要)
- プレイヤー → コンポジット接続 → CRT を GPU テクスチャのままつなぐ (読み戻しをなくす)
- `rarvs-ntsc` の GPU コンポジット比較の失敗を直す (DVD の接続も GPU にできる)
