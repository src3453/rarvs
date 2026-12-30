# 効果音の出典

| ファイル | 出典 | 作者 | ライセンス |
|---|---|---|---|
| `crt-on.wav` | [CRT Computer Monitor Startup](https://freesound.org/people/corkob/sounds/415594/) (Freesound) | corkob | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |
| `crt-off.wav` | [On/Off Button](https://freesound.org/people/Fission9/sounds/693859/)、[CRT TV Switches Off](https://freesound.org/people/Fission9/sounds/693861/) (Freesound) | Fission9 | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |
| `key-down.wav`、`key-up.wav` | [Mechanical Buttons (DaVinci Resolve Advanced Panel)](https://freesound.org/people/PixelProphecy/sounds/497026/) (Freesound) | PixelProphecy (Phil Strahl) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| `cord.wav` | [Light Switch on Lamp](https://freesound.org/people/PixelProphecy/sounds/497020/) (Freesound) | PixelProphecy (Phil Strahl) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| `relay.wav` | [relays-rhythm.aiff](https://freesound.org/people/kasparsj/sounds/513885/) (Freesound) | kasparsj | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |

`crt-on.wav` は、元のファイルの 0.19〜0.80 秒 (スイッチ) と 1.84〜3.60 秒 (消磁) を 60 ms 重ねてつなぎ、モノラル・16 bit にして、終わりをフェードした。

`crt-off.wav` は、On/Off Button の 1.122〜1.422 秒 (切るときのボタン、左右を平均) に、CRT TV Switches Off の 0.673〜0.925 秒 (2 テイク目の 50 Hz のハムと約 15.4 kHz の高音) を、頭をそろえて同じ音量比で重ねた。後者は、左右を混ぜるとハムが弱まるので左だけを使った。それぞれ 40 Hz と 25 Hz の高域通過を掛け、頭 2 ms と終わり (80 ms と 60 ms) をフェードし、モノラル・48 kHz・16 bit にして、ピークを −3 dBFS にそろえた。再生の音量は、前の合成音と A 特性の大きさがそろう値にした。

`key-down.wav` と `key-up.wav` は、ボタンを押す音と離す音を 5 テイクずつ切り出し、0.1 秒おきに並べた。押す音は 12.790、16.408、16.708、19.658、20.352 秒から 56 ms、離す音は 12.858、16.474、16.772、19.718、20.413 秒から 62 ms で、同じ順に対になっている。右チャンネルだけを使い、80 Hz の高域通過を掛け、頭 1 ms と終わり 18 ms をフェードした。テイクどうしの A 特性の大きさをそろえ、モノラル・48 kHz・16 bit にして、それぞれのファイルのピークを −3 dBFS にそろえた。再生の音量は、前の合成音と A 特性の大きさがそろう値にした。

`cord.wav` は、ランプのスイッチを入れる音 (0.140〜0.290 秒) と切る音 (2.369〜2.519 秒) を、当たりが 0.05 秒と 0.17 秒にくるように並べた。左チャンネルだけを使い、80 Hz の高域通過を掛け、それぞれ頭 2 ms と終わり 50 ms をフェードした。2 打目は、前の合成音に合わせて 1 打目より A 特性で 8.3 dB 小さくした。モノラル・48 kHz・16 bit にして、ピークを −3 dBFS にそろえた。再生の音量は、前の合成音と A 特性の大きさがそろう値にした。

`relay.wav` は、元のファイルの 14.350〜14.396 秒 (対で鳴る打音の大きい方) を切り出した。至近距離の録音で高い音に偏っているので、デッキの中で鳴る音に近づけるために 3 kHz の低域通過 (1 次) を掛け、150 Hz の高域通過も掛けた。頭 2 ms と終わり 20 ms をフェードし、当たりが 0.06 秒にくるように頭に無音を足し、モノラル・48 kHz・16 bit にして、ピークを −3 dBFS にそろえた。再生の音量は、前の合成音と A 特性の大きさがそろう値にした。

`lid-open.wav` と `lid-close.wav` は、[UltraRaid_](https://github.com/UltraRaid) から提供を受けた録音 `板 開閉 Denoise3 Cut.flac` (板の開け閉め 6 回、雑音除去済み) から切り出した。謝辞に UltraRaid_ の名前を載せるほかは、このプロジェクトの自作の素材と同じ扱いとする。

| ファイル | 区間 [秒] | 選んだ理由 |
|---|---|---|
| `lid-open.wav` | 6.27〜6.85 (2 回目の開け) | 当たりが一番はっきりしている |
| `lid-close.wav` | 22.74〜23.46 (5 回目の閉め) | 閉める音のうち、これだけ音割れがない |

モノラル・16 bit にし、40 Hz の高域通過を掛け、頭 3 ms と終わり 80 ms をフェードして、ピークを −3 dBFS にそろえた。再生の音量は、前の合成音と A 特性の大きさがそろう値にした。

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

テレビとデッキの画面の文字は、RARVS に内蔵のドットフォント RARVS OSD で描く。RARVS のために作ったもので、漢字は jiskan16 をもとにしている。出典と直し方は `crates/rarvs-osd/fonts/README.md` にある。ここには写しを置かない。

`851tegaki-zatsu-tight.woff2` は、8:51:22 pm 氏の [851手書き雑フォント](https://pm85122.onamae.jp/851fontpage.html) Ver 0.883 を、日本語と欧文に絞って字間を詰めたもの ([利用規約](https://pm85122.onamae.jp/851fontTerm.html): 改造・再配布・商用利用は自由、単品での販売は不可)。
