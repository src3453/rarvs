# reVHS のデモテープ

> **この紹介映像は完成しました。2026-12-24 をもって凍結します。**
> 撮り直しや作り直しはしません。reVHS 本体が変わっても、このフォルダの絵コンテ、テロップ、道具は直しません。
> 映っているのは、録画機能が入る前の reVHS です。壁の箱の線は、デッキの裏ではなくテレビの VIDEO 2 にささっています。
> 下の手順は、作り方の記録として残しています。動かすときは、コミット `3c498ba` の reVHS を使ってください。今の reVHS では、壁の箱とチャンネルの場面が絵コンテどおりになりません。

reVHS を紹介する 57 秒のティザーを作る道具です。reVHS の部屋を撮り、テロップを重ね、RARVS の VHS に通します。reVHS 本体は変えません (撮影のための差し替えは、`studio.mjs` がメモリの上だけで行います)。

仕上がりは `out/revhs-teaser-master.mkv` です。VHS の出力をそのまま入れた可逆のマスターで、FFV1 (RGB 8 bit)・754x480・59.94p・4:3 (SAR 320:377)、音声は PCM 24 bit / 48 kHz です。

```sh
cargo build --release --manifest-path render/Cargo.toml --target-dir ../../target/teaser
node studio.mjs host <撮影>      # デッキの動きを記録する (main damage cable wallbox youtube channels end)
sh render-all.sh                 # 部屋の映像
node studio.mjs sound <撮影>     # 部屋の音 (main と end)
node studio.mjs telop <撮影>     # テロップ
python finish.py                 # つなぐ、音を混ぜる、VHS に通す
```

棚に置くテープの中身 `out/reel.mp4` (`revhs-teaser program` で出した番組をつないだもの) と `out/card.mp4` (終わりのロゴ) は手で作ったもので、上の手順では作り直されません。`out/` を消すときは、この 2 つを残してください。

絵コンテは `takes.js`、テロップは `telop.js`、テープの傷み具合は `finish.py` の `tape()` にあります。公開するときのクレジットは [CREDITS.txt](CREDITS.txt) です。
