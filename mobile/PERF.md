# Android 版の性能

## ベースライン (2026-12-10)

端末: 24040RA98R (MT6886, Cortex-A78 2.8GHz ×2 + A55 2.0GHz ×6), Android 16。
リリース APK (デバッグ鍵で署名)、Rust は `profile.release`。熱状態 0。暗い被写体で計測。
目標は 29.97 fps (33.4 ms/フレーム、2 フィールド)。

### アプリ (STATS の値、0.5 秒窓の中央値、ms)

| | tape OFF (n=35) | tape ON (n=81 / 113) |
|---|---|---|
| FPS | 23.6 | 15.6 / 15.9 |
| frame | 41.2 | 63.7 / 62.4 |
| convert | 3.2 | 3.0 |
| camera | 1.5 | 1.8 |
| encode | 19.7 | 17.1 |
| tape | 0 | 26.8 |
| decode | 16.1 | 13.6 |
| bitmap + draw | 0.5 | 0.5 |

起動直後の数秒は 100〜150 ms/フレーム。

### 端末上の `bench` (既定パラメータ、tape ON、150 フレーム、ms/フレーム)

| スレッド | 割り当て | ms |
|---|---|---|
| 8 | 自由 | 58.6 / 64.1 / 66.1 |
| 6 | 自由 | 69.5 |
| 4 | 自由 | 126.0 |
| 2 | 自由 | 152.5 |
| 1 | 自由 | 155.0 |
| 2 | A78 ×2 (`taskset c0`) | 53.3 / 51.4 / 53.4 |
| 2 | A55 ×2 (`taskset 03`) | 247.1 |

adb shell から実行しているので、スケジューラの扱いはアプリと違う。
参考: 開発機の Mac では 14.8 ms。

## 試したこと: rayon を大きいコアに固定 (効果なし、2026-12-10)

2 スレッドを cpu6-7 に固定した版と固定なしを比べた (tape ON、90 秒冷却して交互に 3 回、frame ms)。

| | 回ごとの値 | encode | tape | decode |
|---|---|---|---|---|
| 固定なし (8 スレッド) | 66.2 / 67.5 / 67.2 | 15 | 22 | 22 |
| 固定 (2 スレッド) | 78.5 / 63.8 / 63.0 | 17〜19 | 27〜28 | 14〜23 |

差は最大 5% 程度で、固定側は 1 回大きく外れた。採用しない。

- 固定なしでも、起動時にプロセスが cpu6-7 に制限されて rayon が 2 スレッドになる回があった。
  上のベースラインはスレッド数を記録していないが、段階ごとの値は 2 スレッドの形に近い。
- 比較するときはスレッド数 (`/proc/PID/task/*/status`) と温度を記録し、間に冷却を入れる。
  冷却なしで続けて測ると 61 → 102 ms まで遅くなった。

## プロファイル (2026-12-10)

端末上の `bench` (既定パラメータ: tape ON、輝度は Simple モデル。A78 ×2、2 スレッド) を
simpleperf (`cpu-clock:u`, dwarf) で記録し、アドレスをソース行に対応づけて集計した。CPU 時間の割合 (概数):

| 場所 | 割合 | 内容 |
|---|---|---|
| `rarvs-ntsc/src/tape/mod.rs` と内側のフィルタ・乱数 | 約 33% + libm 7% | 1 サンプルごとに直列の IIR 約 10 本。IMD の `sin_cos` |
| `rarvs-composite/src/encoder.rs` とフィルタ・ラスタ | 約 28% | 画素ごとのスカラー処理 |
| decoder | 約 10% | |
| `session.rs` の `convert` / deinterlace | 各約 5% | |

改善の候補 (効果は未計測):

1. encoder: `video_yiq` を 1 画素につき 3 回呼んでいる (Y, I, Q)。行の YIQ を一度だけ作る。出力は変わらない。
2. tape: IMD の `(2.0 * cu_phase).sin_cos()` (Simple モデル) を回転の漸化式か表にする。出力がわずかに変わる。
3. tape (Simple モデル) と encoder の IIR を 8 ラインまとめて回す (`F32x8` / `Lane`)。
   Fm モデルの経路には既にある仕組み。効果は一番大きい見込み。
4. `convert`: 画素ごとの浮動小数と `match` を、整数演算と事前計算にする。

プロファイル用のビルドは `CARGO_PROFILE_RELEASE_STRIP=false`
`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` を付ける。

## 改善 3: tape (Simple モデル) と encoder の 8 ライン化 (2026-12-10)

出力は変更前とビット単位で一致 (10 通りのパラメータで 6 フィールドのハッシュを比較。`VHS_SIMD=scalar` も一致)。

端末の `bench` (tape ON、A78 ×2、2 スレッド、3 回ずつ): 48〜53 → 35.5〜40 ms。
tape の変更だけの時点では 43〜45 ms。8 スレッドは 53〜68 ms でばらつき、差がはっきりしない。
Mac は 7.4 → 6.1 ms。

アプリ (この時の端末の設定は tape OFF、input 処理あり。frame / encode、ms の中央値):

| スレッド | 変更前 | 変更後 |
|---|---|---|
| 8 | 79.5 / 15.5、80.9 / 16.8 | 73.7 / 10.1、72.3 / 9.8 |
| 2 | 63.9 / 17.2 | 72.5 / 12.5 (温度が高い回) |

encode は 3〜4 割短くなったが、frame の短縮は 8 スレッドで約 9%。tape の効果はアプリでは未計測。
この設定では input の段が約 29 ms で一番重い。

## 計測方法

アプリは STATS を ON にして `adb logcat -s rarvs-perf`。
`bench` は NDK の clang をリンカに指定して
`cargo build --release -p rarvs-mobile --target aarch64-linux-android --example bench`、
`/data/local/tmp` に push して実行する (`RAYON_NUM_THREADS`, `taskset`)。

## 入力調整の使い回し (2026-12-10)

アプリは同じカメラ画像で 2 フィールドを処理するので、`InputAdjust::process_rgb` は入力と設定が
前回と同じなら結果を再利用する。出力は変わらない。
Mac (754×480、ぼけ + 輪郭強調 + 彩度) で、再計算 2.7 ms に対し再利用は 0.02 ms。端末では未計測。

## GPU 版 (Slang / wgpu) との比較 (2026-12-10)

カメラ変換・エンコーダ・テープ (Simple モデル)・受像機・RGBA8 への詰め直しをすべて GPU で回す
`rarvs_mobile::gpu::GpuSession` を追加した (`--features gpu`)。
CPU に残るのは、テープの欠陥・走行系のフィールドごとの計画と VBI のライン。
出力は CPU 版とほぼ一致する: テープ単体で平均 0.00004 IRE (`rarvs-ntsc/tests/gpu_tape.rs`)、
セッションで平均 0.0005 LSB 未満 (`rarvs-mobile` の `gpu_matches_cpu`)。

端末の `gpu_bench` / `bench` (既定パラメータ、150 フレーム、ms/フレーム)。60 秒の冷却をはさんで交互に 3 回:

| | 1 回目 | 2 回目 | 3 回目 |
|---|---|---|---|
| GPU (Mali-G610 MC4, Vulkan)、tape ON | 41.2 | 42.3 | 40.7 |
| GPU、tape OFF | 36.3 | 35.1 | 29.7 |
| CPU、A78 ×2 (`taskset c0`, 2 スレッド) | 33.6 | 33.9 | 33.0 |
| CPU、8 スレッド | 73.5 | 70.1 | 57.6 |

- GPU 版はフレームごとのばらつきが大きい (中央値 38〜40、p90 54〜56、最大 69〜73 ms)。
  GPU のクロックの上下とフィールドごとの submit が効いているとみられる (未確認)
- CPU 時間 (`time` の user + sys): GPU 版は 180 フレームで約 3.9 秒、CPU 版 (A78 ×2) は 160 フレームで約 8.8 秒。
  1 フレームあたり 約 21 ms と 約 55 ms。GPU 版は CPU を 4 割ほどしか使わない
- 速さは A78 ×2 の CPU 版に届いていない。目標の 33.4 ms/フレームにも届かない

カーネルごとの GPU 時間 (タイムスタンプ、1 フィールド、ms、3 回の範囲):

| vhsPrepare | vhsEncode | vhsSyncAfc | vhsShift | vhsVertical | vhsSeparate | vhsBurstLock | vhsDemod | vhsResolve | tapeLine | tapeDropouts | tapeTransport | 計 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 0.8〜1.0 | 1.0〜1.2 | 0.3 | 0.6〜0.7 | 3.0〜3.6 | 0.6 | 0.4〜0.5 | 0.4〜0.5 | 0.5〜0.6 | 3.1〜4.2 | 0.0 | 0.8〜1.0 | 11.4〜14.3 |

重いのは 1 ワークグループで直列に回す vhsVertical と、ライン数 (263) のスレッドしかない tapeLine。
1 フレーム (2 フィールド) のカーネルの和は 23〜29 ms で、壁時計の残りは submit と待ちの分。

改善の候補 (未着手):

1. フレームを重ねる: 実装して計測済み (下の「フレーム重ねの効果」)
2. tapeLine を分割する: 輝度と色の経路をスレッドに分ける、またはチャンク化 (乱数の消費がベアディングで変わるのが難点)
3. vhsVertical の直列部分を減らす

参考: 開発機 (Apple M4, Metal) は GPU 4.7 ms、CPU 5.8 ms。

### フレーム重ねの効果 (2026-12-10)

`GpuSession::set_overlap` (読み戻しを次のフレームで受け取る) を同じ端末で測った。
`gpu_bench` (`OVERLAP=1`) / `bench`、既定パラメータ、150 フレーム、ms/フレーム。
60 秒の冷却をはさんで交互に 3 回、全回で熱状態 0。

| | 1 回目 | 2 回目 | 3 回目 | p90 (3 回の範囲) |
|---|---|---|---|---|
| GPU、tape ON | 40.0 | 40.2 | 39.3 | 52〜53 |
| GPU、tape ON、重ね | 26.7 | 27.2 | 27.2 | 30〜35 |
| GPU、tape OFF | 37.9 | 32.0 | 30.4 | 41〜55 |
| GPU、tape OFF、重ね | 20.4 | 18.2 | 18.9 | 21〜30 |
| CPU、A78 ×2 (`taskset c0`, 2 スレッド)、tape ON | 31.6 | 30.6 | 31.4 | (出力なし) |

- 重ねると tape ON で約 3 割、tape OFF で約 4 割短くなり、平均では目標の 33.4 ms に収まる。
  tape ON では CPU 版 (A78 ×2) より約 4 ms 速い
- 最大値は重ねても 38〜48 ms あり、目標を超えるフレームが残る
- 代わりに表示が 1 フレーム遅れる
- `gpu_bench` はフレームを間隔を空けずに流す。アプリでの値は次の節

Windows (RX 7600, Vulkan) でも `gpu_compare` / `gpu_camera` / `gpu_tape` と `rarvs-mobile` の GPU テストは通る。
Windows からの端末向けビルドでは、リンカに `windows-x86_64/bin/aarch64-linux-android29-clang.cmd` を指定する。

### アプリにつないだ後 (2026-12-10)

アプリは `rarvs_mobile::engine::Engine` を使う。GPU 版 (フレーム重ねあり) で処理できる設定なら GPU、
そうでなければ CPU に切り替える。GPU のエラーが一度出たら、以後は CPU のままにする。
STATS の `GPU %` が GPU で処理したフレームの割合、`gpu` がフィールドと読み戻しの待ち時間。

リリース APK、新規インストール直後の既定パラメータ (tape ON)、暗い被写体、約 60 秒 (114 窓の中央値):

| FPS | frame | gpu | 窓ごとの最大 frame | GPU % | 熱状態 |
|---|---|---|---|---|---|
| 24.7 | 7.3 ms | 4.9 ms | 12.5 ms (全体の最大 38.6) | 100 | 0 |

- `frame` はアプリの解析スレッドが 1 フレームに使う時間で、GPU の処理はカメラの待ち時間に重なる。
  ベースラインの 62〜64 ms (tape ON) から短くなった
- FPS はカメラの供給で決まっている (暗いので露光が長いとみられる)。明るい被写体では未計測
- 端末上で `rarvs-mobile` のテスト 11 件が通り、GPU と CPU の出力の差は平均 0.000 LSB
  (4 方向の回転、設定の変更、乱れを含む)
- 録画、傾き・スワイプ、MENU の操作は GPU 版では実機で未確認

### 直した性能の不具合: vhsPrepare の groupshared の 0 埋め

wgpu は既定でワークグループのメモリを 0 で埋める。vhsPrepare は 20 KB のタイルを持ち、ワークグループが数千あるので、
入力を差し替えるたびに約 26 ms かかっていた (Apple M4。カーネルの中身を空にしても同じ)。
タイルは読む前に必ず書くので、このカーネルだけ 0 埋めを切った (`zero_initialize_workgroup_memory: false`)。0.13 ms になる。
デスクトップの GPU 経路でも入力が毎フレーム変わるときに効く。

### 計測方法

```
BIN=$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$BIN/aarch64-linux-android29-clang \
  cargo build --release -p rarvs-mobile --features gpu --target aarch64-linux-android --example gpu_bench --example bench
```

`gpu_bench` は `CPU=0` で CPU 版を省き、`TAPE=0` / `VBI=0` でテープ・VBI を切る。
シェーダーの生成は `crates/rarvs-ntsc/scripts/build-shaders.ps1` (tape) と `crates/rarvs-mobile/scripts/build-shaders.ps1` (mobile)。
