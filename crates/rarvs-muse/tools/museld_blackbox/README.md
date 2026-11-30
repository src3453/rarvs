# museld との黒箱テスト

rarvs-muse のエンコーダ出力を、実信号（ハイビジョン LD）を復号できている独立実装 museld（musecpp の後継、GPL-3.0）で
復号し、信号形式が正しく解釈されるかを確かめる。museld のコードはこのリポジトリに取り込まない。
バイナリは作者の GitHub リリース（`museld-windows-x86_64.zip`）を別の場所に展開して使う。

```powershell
python crates/rarvs-muse/tools/museld_blackbox/make_chart.py chart.png
cargo run -p rarvs-muse --release --example muse_encode -- chart.png chart.u16 8 --still
cargo run -p rarvs-muse --release --example muse_decode -- chart.u16 rarvs_muse_dec.png 3
museld.exe --no-keys --input-type muse-16 --export-frame museld_dec.png --export-frame-at 0.15 chart.u16
python crates/rarvs-muse/tools/museld_blackbox/predict_museld.py chart.png rarvs_muse_dec.png museld_dec.png
```

`predict_museld.py` は、rarvs-muse が送った値に museld の出力段（公開されている振る舞い: 画像レベル 24.6〜206.6、
色差 × 0.707、BO.786 の逆マトリクス、CRT ガンマ 2.2、SMPTE C → sRGB）をかけた予測値と、museld の PNG を
25 個のパッチで比べる。差が 4/255 未満なら成功とする。

## 結果（2026-11-29、museld v0.6.0）

- 同期、制御信号、標本位相、エンファシス、伝送ガンマ、静止部の 4 フィールド再構成はすべて museld に通った。
- museld の出力は予測と最大 1.8/255、平均 0.5/255 で一致した。
- 起動直後に `Inconsistent phases for inter frame interpolation` が 2 回出る（最初のフィールドには前フィールドの
  制御信号がないため）。以後は出ない。
- 原画との差は museld 側の出力変換による: 黒・白を LD のテストディスクで測った 35/218（伝送値）に合わせているため
  コントラストが伸び、原色は SMPTE C → sRGB 変換を通る。

## 実信号での復号（2026-11-29）

museld の回帰テスト用の LD キャプチャ（`https://madeye.org/ld-captures/public/museld-testdata/` の
`muse-sony-test-disc-120s.ldf`、`muse-ursa-minor-blue-120s.ldf`）を museld で `muse-16` に変換し、rarvs-muse で復号した。

```powershell
museld.exe --no-keys --no-sync --no-video --no-audio --write-muse16 ursa.u16 muse-ursa-minor-blue-120s.ldf
cargo run -p rarvs-muse --release --example muse_decode -- ursa.u16 ursa_f40.png 40
```

同期・レベル推定・制御信号（全フレーム誤りなし）・静止部の再構成が実信号で動いた。動いている部分は動き適応がないため
輪郭がぎざぎざになる。b9 の位相系列はこの実信号に合わせた。
