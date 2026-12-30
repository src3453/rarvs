# reVHS のデモテープ 2

録画機能が入ってからの reVHS を紹介する、57 秒のティザーを作る道具です。流れ、長さ、曲は[最初のデモテープ](../teaser/README.md) (凍結) と同じで、次のところが違います。

- 早送りで見せる 5 つの場面を、テープの傷み、壁の箱とデッキの裏の LINE IN、録画、YouTube の取り寄せ、時計と窓の光にした (S 端子と深夜放送の場面は外した)
- 部屋は画質「高」で撮る。照り返しと被写界深度が付く。モーションブラーは、場面の切り替わりで絵が流れるので切る
- 仕上げの VHS は TBC を通す
- 早送りのノイズバーは、「早送り」の字とテロップのあいだに置く (`finish.py` の `bars`)。バーの下の色のずれは、`chroma_lock_lines` を短くして早めに戻す
- 仕上げのデッキの文字は、RARVS のプリセット「据え置きデッキ (漢字、動作で切り替え)」(jiskan16) を `osd.mjs` で読んで使う。部屋のテレビに出る文字は、reVHS のもの (半角カナ) のまま

reVHS 本体は変えません (撮影のための差し替えは、`studio.mjs` がメモリの上だけで行います)。仕上がりは `out/revhs-teaser2-master.mkv` です。FFV1 (RGB 8 bit)・754x480・59.94p・4:3 (SAR 320:377)、音声は PCM 24 bit / 48 kHz です。

```sh
cargo build --release -p revhs --target-dir ../../target/teaser
cargo build --release --manifest-path render/Cargo.toml --target-dir ../../target/teaser
node studio.mjs host <撮影>      # デッキの動きを実時間で記録する (main damage wallbox rec youtube clock end)
sh render-all.sh                 # 部屋の映像
node studio.mjs sound main       # 部屋の音。ほかに sound main tv と sound end
node studio.mjs telop <撮影>     # テロップ
python finish.py                 # つなぐ、音を混ぜる、VHS に通す
```

`host` は実時間で動くので、ほかのビルドなどで CPU が埋まっているときは録らないでください。並べて動かすのは 2 本までです。`node studio.mjs still <撮影> <秒,秒,…>` と `sh montage.sh <撮影> <列>` で、構図を確かめられます。

壁の箱に来ている映像は、`revhs-teaser2 spout` が Spout2 で送るデモ番組です。ほかのアプリのウィンドウは映りません。

棚に置くテープの中身 `out/reel.mp4` と終わりのロゴ `out/card.mp4` は、最初のデモテープの `out/` から写したものです。`out/` を消すときは、この 2 つを残してください。

公開するときのクレジットは [CREDITS.txt](CREDITS.txt) です。
