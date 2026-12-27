# reCamcorder

ゲームの画面を、カムコーダーで撮った映像にする。[RARVS](../README.md) の派生プロジェクト。
テープの信号処理は RARVS のものを使い、reCamcorder はカメラとしての動きを受け持つ。

## 構成

| 場所 | 内容 |
| --- | --- |
| `core/` (`recam-core`) | カムコーダー本体。ゲームにも GPU にも依存しない |
| `ffi/` (`recam-ffi`) | C ABI。`recamcorder.dll` と [`recamcorder.h`](ffi/include/recamcorder.h) |
| `gmod/` (`recam-gmod`) | Garry's Mod のアドオンと DLL。[導入と使い方](gmod/README.md) |

## コアが受け持つもの

| 部分 | 内容 | ソース |
| --- | --- | --- |
| ズーム | 加減速するモーター、光学ズームとその先のデジタルズーム | `camera/zoom.rs` |
| 手ブレ | 構えの揺れ、歩行、着地、向きを変えたときの遅れ | `camera/shake.rs` |
| 手振れ補正 | 電子式。ずらせる範囲は画角の 4 % | `camera/steady.rs` |
| 光学系 | コントラスト AF (速さは変えられる)、マニュアルフォーカス、被写界深度、絞り、歪み、周辺減光、ピントによる画角の変化、グレア、レンズフレア、レンズの汚れ (手振れ補正で動く)、スミア | `camera/focus.rs`, `camera/mod.rs` |
| 露出 | 撮れた映像の明るさを見て絞りと増感を動かす。増感するとノイズが増える。絞りは手動でも決められる | `camera/exposure.rs` |
| ライト | ビデオライト (点けると電池が 1.8 倍の速さで減る) と赤外ライト | `camera/exposure.rs` |
| ナイトビジョン | 赤外線フィルターを外したセンサー | `camera/exposure.rs` |
| 画面表示 | REC、カウンタ、電池、テープ残量、ズーム、日時など | `camera/display.rs` |
| マイク | 風切り音、振動、ズームのモーター音、自動録音レベル、音割れ | `mic.rs`, `sound.rs` |
| 衝撃 | 着地・衝突・ダメージの強さを求め、テープの浮きとサーボの乱れとして録画に出す | `camera/impact.rs`, `shock.rs` |
| テープ | RARVS を CPU で動かす。GPU で動かすホストは使わない | `engine.rs` |
| 録画しない表示 | テープを通さず、ファインダーか映像出力の絵を出す (`picture`)。GPU で動かすホストは自分でテープを外す | `engine.rs` |

コアが決めるのは「どう描くか」の数値まで。ぼかしや歪みを画面に掛けるのはホストのシェーダーの仕事になる。

## ホストごとの機能

ホストは、描けるものを `recam_create` のビットで伝える。コアは描けないものを止め、残りの動きを合わせる。

| 機能 | ビット | Garry's Mod | Unity / Unreal Engine / Minecraft など |
| --- | --- | --- | --- |
| 深度によるボケ | `RECAM_DEPTH_BLUR` | ○ | ○ |
| 歪み、周辺減光、デジタルズーム、グレア、フレア、汚れ | `RECAM_LENS` | ○ | ○ |
| 露出とノイズ | `RECAM_EXPOSURE` | ○ | ○ |
| スミア | `RECAM_SMEAR` | ○ | ○ |
| ライト | `RECAM_LAMPS` | ○ (自分の画面だけ) | ○ |
| HDR の映像を露出に使う | `RECAM_HDR` | HDR のマップだけ (白の 16 倍まで) | ○ |
| シャッター時間によるモーションブラー | `RECAM_MOTION_BLUR` | ○ (自分で動く物は 8 個まで) | ○ |
| テープの処理 | | CPU | GPU。CPU も選べる |

Garry's Mod は D3D9 で、計算シェーダーも浮動小数点の映像も使えないため、機能を限った版になる。
その制約をコアには持ち込まない。ほかのホストは上の機能をすべて使う前提で作る。

**今あるのはコア、C ABI、Garry's Mod 版。** Unity と Unreal Engine のパッケージ、Minecraft の MOD はまだない。

## ホストの作り方

1. `recam_create` に使える機能を渡し、`recam_set_settings` と `recam_set_tape` で設定する
2. 毎フレーム `recam_step` にプレイヤーの動きを渡し、返ってきた向き・位置・画角でカメラを描く
3. 1 秒に約 20 回、`recam_probe_place` の 9 方向へレイを飛ばし (広がりは `recam_output.af_reach`)、距離と明るさを `recam_set_probes` に渡す
4. 描いた映像に、ボケ (絞りの形。羽根 2 枚のひし形か、3〜12 枚の正多角形) → モーションブラー (`recam_output.shutter` の間の動き) → 歪み・周辺減光・グレア・スミア → 露出とノイズの順に効果を掛ける。
   ノイズはテープに渡す大きさに縮めた後で、1 画素に 1 つずつ加える (先に加えると、縮小で行ごとに強さが変わり横縞になる)
5. テープに通す
   - GPU: ホスト側で RARVS の GPU 経路を動かす。画面表示は `recam_osd` の文字列を使い、映像の平均の明るさを `recam_input.level` に渡す。衝撃の強さは `recam_output.shock` に出る
   - CPU: `recam_push_picture` に 4:3 の映像を渡し、`recam_pull_picture` で結果を受け取る。明るさは自動で測る
   - 速度に表れない衝撃 (ダメージ、爆風) は `recam_input.impact` で知らせる
6. 音声スレッドで `recam_process_sound` を呼ぶ

| ホスト | 呼び方 |
| --- | --- |
| Unity | C# の P/Invoke。構造体は `recamcorder.h` と同じ並び |
| Unreal Engine | C++ プラグインから `recamcorder.h` を直接使う |
| Minecraft | Java の Foreign Function & Memory API か JNA |

構造体や関数を変えたら `RECAM_ABI_VERSION` を上げる。

## 確認

```powershell
cargo test -p recam-core -p recam-ffi -p recam-gmod --lib
```
