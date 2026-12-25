# 効果音の出典

| ファイル | 出典 | 作者 | ライセンス |
|---|---|---|---|
| `crt-on.wav` | [CRT Computer Monitor Startup](https://freesound.org/people/corkob/sounds/415594/) (Freesound) | corkob | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |

元のファイルの 0.19〜0.80 秒 (スイッチ) と 1.84〜3.60 秒 (消磁) を 60 ms 重ねてつなぎ、モノラル・16 bit にして、終わりをフェードした。

# インパルス応答の出典

どちらも 2026-12-24 に取得した。

| ファイル | 出典 | 作者 | ライセンス |
|---|---|---|---|
| `tv-speaker-ir.wav` | [`AK-SPKRS_015.wav`](https://github.com/idiap/acoustic-simulator/tree/master/impulse-responses-original/devices/adventure-kid/ak-spkrs) (AK-SPKRS、[AdventureKid](http://www.adventurekid.se/akrt/free-reverb-impulse-responses/)) | AdventureKid | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| `room-ir.wav` | [`Old Home Living Room.wav`](https://github.com/itsmusician/IR-Library) (Conner's Impulse Response Library) | Conner | MIT ([表示](../../../../THIRD_PARTY_NOTICES.md)) |

- `tv-speaker-ir.wav`: モノラル、48 kHz、24 bit にし、30 ms に切って終わりをフェードした。前に使っていたフィルターと、番組の音楽 6 曲で平均の音量がそろうように、大きさを合わせた。
- `room-ir.wav`: 直接音の山から 2.5 ms 後までを除き (頭 1 ms はフェード)、0.45 秒に切って終わり 0.1 秒をフェードした。24 bit。

# テクスチャの出典

すべて 2026-12-24 に取得した。どれも [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) ([Poly Haven](https://polyhaven.com/license)、[ambientCG](https://docs.ambientcg.com/license/))。

| 素材 | 使っている場所 |
|---|---|
| [Black Walnut Veneer 02](https://polyhaven.com/a/black_walnut_veneer_02) (Poly Haven) | `models/room.glb` の台、戸棚、額縁、幅木 |
| [Wood Floor](https://polyhaven.com/a/wood_floor) (Poly Haven) | `models/room.glb` の床 |
| [Walnut Veneer 02](https://polyhaven.com/a/walnut_veneer_02) (Poly Haven) | `models/shelf.glb` の棚 |
| [Fabric 030](https://ambientcg.com/view?id=Fabric030) (ambientCG) | `models/room.glb` の壁紙 |
| [Cardboard 004](https://ambientcg.com/view?id=Cardboard004) (ambientCG) | `models/parcel.glb`、`models/box.glb` |
| [Metal 009](https://ambientcg.com/view?id=Metal009) (ambientCG) | `models/mechanism.glb` のシャーシと電源、`models/deck.glb` の前面の凹凸と粗さ |
| [Plastic 004](https://ambientcg.com/view?id=Plastic004) (ambientCG) | `textures/plastic-*.jpg` (樹脂のしぼ) |

- 色は、部屋の明るさが変わらないように、前に使っていた色の平均に合わせた。粗さも、材質ごとに平均を変えた。
- 大きさは 512〜2048 px に縮め、JPEG にした。AO・粗さ・金属は 1 枚にまとめた (R・G・B)。
- 段ボールは、剥がれた跡をまわりの色で埋め、段の筋を色にも少し足した。
- `models/mechanism.glb` の基板の画像は、このプロジェクトで部品の配置に合わせて作った。印刷の文字は、KiCad でも使われている線の字体 [NewStroke](http://vovanium.ru/sledy/newstroke/en) (Vladimir Uryvaev、CC0 1.0、作者のサイトの版) で描いた。字体のファイルは入れていない。

# 字体の出典

テレビとデッキの画面の文字は、RARVS に内蔵のドットフォント RARVS OSD で描く。RARVS のために作ったもので、漢字は jiskan16 をもとにしている。出典と直し方は `crates/rarvs-composite/fonts/README.md` にある。ここには写しを置かない。

`851tegaki-zatsu-tight.woff2` は、8:51:22 pm 氏の [851手書き雑フォント](https://pm85122.onamae.jp/851fontpage.html) Ver 0.883 を、日本語と欧文に絞って字間を詰めたもの ([利用規約](https://pm85122.onamae.jp/851fontTerm.html): 改造・再配布・商用利用は自由、単品での販売は不可)。
