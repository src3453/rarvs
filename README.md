# RARVS (Roughly Accurate Retro Video Simulator)

[English](README.en.md) | 日本語

磁気テープ (VHS) の記録・再生をシミュレートして映像を劣化させるツール。
旧 Python 版 (`obsolete/vhs_next.py`) を Rust + Tauri で書き直したもの。

NTSC-CRT などの既存プロジェクトは主に NTSC のエンコード/デコードと CRT 表示を扱う。
このプロジェクトは、その間に入る **磁気テープの記録・再生経路** を物理的にモデル化することに重点を置く。

## 構成

```
crates/rarvs-core          共通 DSP、SIMD、決定論的 RNG、画像バッファ
crates/rarvs-magnetic-core 磁性体モデル (tanh / Jiles–Atherton)
crates/rarvs-tape          共通 FM チャネル、ヘッド損失、ドロップアウト
crates/rarvs-composite     NTSC/PAL コンポジット符号化・受信・OSD・GPU (ntsc / pal の親クレート)
crates/rarvs-ntsc          NTSC/VHS テープ経路とパイプライン (コンポジット本体は rarvs-composite)
crates/rarvs-pal           PAL の GPU シェーダーヘルパー (CPU 色処理は rarvs-composite)
crates/rarvs-fx            RF / TBC / キャプチャ / インターレース解除 / 音声の効果
crates/rarvs-cc            EIA/CEA-608 字幕の符号化・受信・表示
crates/rarvs-dv            DV / Digital8 の 25 Mbps 記録・再生モデル
crates/rarvs-dvdvideo      DVD-Video の MPEG-2 記録・再生とプレイヤー接続
crates/rarvs-ld           LaserDisc (CAV/CLV・ビデオ FM・VBI・ディスク欠陥)
crates/rarvs-tubecam       撮像管カメラ CPU/GPU 経路
crates/rarvs-muse          MUSE CPU/GPU 経路 (ITU-R BO.786, Slang → wgpu)
crates/rarvs-wvhs          W-VHS HD モード (rarvs-core / magnetic-core / tape に依存)
crates/rarvs-jtes          JTES 文字多重のデータ・符号・波形
crates/rarvs-ffi           レンダーホスト向け C ABI
src-tauri                  Tauri バックエンド (入力・処理スレッド・録画)
                 Cargo package: rarvs-gui
src               Svelte フロントエンド (プレビュー・パラメータ UI)
integrations      Blender アドオン、Unity URP/HDRP パッケージ、OpenFX プラグイン
obsolete/vhs_next.py       旧実装 (参照用)
```

### 信号の流れ

```
RGB 画像 ─ encoder ─▶ コンポジット信号 (4fsc, 910 サンプル/ライン, IRE)
         ─ rf ──────▶ 放送受信 (録画前の RF)                           ※任意
         ─ tape ────▶ 記録/再生経路 → 媒体欠陥 → 走行系 (時間軸誤差)
         ─ rf ──────▶ RF 接続 (スノー, ゴースト, ビート妨害)            ※任意
                      (rf.placement: after_tape / before_tape / both)
         ─ decoder ─▶ 受像機 (水平 AFC, Y/C 分離, バースト同期検波) ─▶ RGBA
         ─ capture ─▶ ADC → 色差間引き → DCT 圧縮 (MPEG-2 風)       ※任意 ─▶ RGBA

音声 (書き出し・動画ファイル再生時) ─ audio ─▶ テープ音声トラック → 再生機・キャプチャ機器 ─▶ AAC
```

- VHS/NTSC の経路は 1 入力フレームを 1 フィールド (59.94 Hz) として処理し、754×480 で出力する (4:3 で表示)。MUSE/W-VHS は 1122×1032 の 16:9、DV はフレーム単位の処理となる
- 信号はすべて 1 次元のコンポジット信号として扱う。ドットクロールやクロスカラーは
  画素単位のエフェクトではなく、デコーダの Y/C 分離の結果として現れる
- 時間軸誤差は同期信号とバーストを含むライン全体をずらす。補正は受像機側の AFC と
  バースト位相同期に任せるため、遅い変動は吸収され、速い変動は残る

### OSD (画面表示)

文字・レベルメーター・ドット絵の要素を組み合わせる (`crates/rarvs-composite/src/osd/scene.rs`)。アプリの「OSD を編集…」で、映像の上に重ねて編集する。

- 要素ごとに重ねる場所を選ぶ: テープの前 (記録され、テープの劣化を受ける) / テープの後 (デッキの出力) / 取り込みの前 / 最後 (劣化しない)
- テープの残りとバッテリーはシミュレーション。レベルメーターは処理後の音声に合わせて動き、音声のない入力ではシミュレーションになる
- 角の補間: SAA5050、EPX (Scale2x / 3x)、MMPX、xBR、OmniScale。移植元のライセンスは [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)
- MUSE / W-VHS / DVD-Video / LaserDisc / Video CD の経路では出ない

### テープモデル (`crates/rarvs-tape/` と `crates/rarvs-ntsc/src/tape/`)

| 経路 | 現在のモデル |
| --- | --- |
| 輝度 (FM) | Y/C 分離 → 帯域制限 → エンファシス → ホワイトクリップ → FM 記録 (磁性体は tanh または JA PoC) → 再生帯域・ノイズ → 復調 → ディエンファシス → 再生ピーキング → パラメトリック EQ (4 バンド) |
| 色 (低域変換) | 複素包絡線で等価的に処理: 狭帯域化 → 磁気飽和 → AM/位相ノイズ → Y/C 遅延 |
| 磁性体 | tanh / 線形。Jiles–Atherton は FM 輝度 RF のみ、ラインごとに初期化して 4 倍処理する PoC |
| 媒体 | ドロップアウト (DOC あり/なし)、しわ (流れる帯状ノイズ)、ヘッド目詰まり (一瞬の砂嵐) |
| 走行系 | ジッタ、ワウフラッタ、スキュー、ヘッド切替、トラッキングずれ (ノイズバー)、垂直揺れ |

### 再生・視聴環境のモデル

NTSC の忠実さだけでなく「実際に再生して取り込んだらどう見えるか / 聞こえるか」を足す段。

| 段 | モデル |
| --- | --- |
| RF 接続 (`rf.rs`) | コンポジットのまま: チューナ帯域の白色雑音 (同期にも乗る)、反射波ゴースト、ビート妨害、音声搬送波との 920 kHz ビート |
| キャプチャ (`capture/`) | BT.601 変換とレベル取り違え (黒浮き/黒つぶれ)、ADC ビット数、4:2:0 / 4:1:1 / 4:2:2 間引き (インターレース素材での色にじみ込み)、8×8 DCT + MPEG-2 量子化マトリクス、動き補償 P フレーム (閉ループ)、GOP、符号量見積もりによるレート制御 (ノイズが符号量を食い画質が呼吸する)、コマ落ち |
| 音声 (`audio.rs`) | リニア: ステレオ (左右別トラック)・帯域制限・ヘッドバンプ・磁気飽和・温かみの飽和 (偶数・奇数倍音)・ワウフラッタ (変調遅延線)・ヒス (ホワイト / ピンク / ブラウンを選択、量がゆっくり揺れる)・トラック間の漏れ話・ドロップアウト。Hi-Fi FM: プリエンファシス → 2:1 コンパンダ (圧縮) → 偏移限界のソフトクリップ → **1.3/1.7 MHz (NTSC)・1.4/1.8 MHz (PAL) の FM 搬送波を実生成** → キャリア低下・RF 雑音 → **I/Q 混合・位相差検波で復調** (RF 雑音量は独立に調整可) → コンパンダ (伸長) → ディエンファシス。59.94 Hz のヘッド切替バズ (トラッキングずれで悪化)。周辺機器: 電源ハム、AGC のポンピング、ADC のサンプリング周波数・ビット数、AAC ビットレート。**映像と欠陥を共有** (`video_sync`): 同じテープなので、映像のトラッキングずれ・しわ・ドロップアウト・ワウ・ヘッド切替が同じ時刻に音声へも出る (`rarvs-tape/src/defects.rs`。Hi-Fi はノイズバーの通過でキャリアが落ち、リニアはしわ・ドロップアウトでこもる。目詰まりとトラッキングは回転ヘッドだけなのでリニアには効かない) |

受像機の同期分離は実機同様に積分してからスライスするので、スノーが多少あっても水平同期は保たれる。

### DV (MiniDV / Digital8)

テープ形式を DV / Digital8 にすると、アナログテープ経路の代わりに `crates/rarvs-dv` の簡易 DV 記録・再生モデルを使う。
25 Mbps を想定した YCbCr 標本化、DCT・量子化、セグメント単位の固定符号量、データ誤り・ECC・エラー修整を扱う。
DV ビットストリームを生成する実装ではなく、規格の量子化表や符号化は傾向に合わせた近似。
コンポジット経路を無効にすればデジタル出力、オンにすればデッキのアナログ出力経路を通せる。

### DVD-Video

`crates/rarvs-dvdvideo` は DVD-Video を **実際の MPEG-2 エレメンタリストリーム** として扱う。
I/P フレーム、4:2:0、720×480 / 720×576、量子化マトリクス、動き補償、GOP、レート制御を備え、
出力した `.m2v` は ffmpeg でそのまま復号できる。ディスクの傷・読み取り誤りはビットストリームに与え、
デコーダはスライスを再同期してマクロブロック単位で隠す。

プレイヤー出力は `DvdOutput` で選ぶ。`Direct` (HDMI) は復号した YCbCr を DAC・色差アップサンプリングして
そのまま返す。`Composite` / `SVideo` / `Component` はプレイヤーの RGB 出力を `rarvs-composite` の
コンポジット符号化・受像機に通すので、ドットクロール・クロスカラー・Y/C 分離の差がそのまま出る。
接続経路はフィールド単位で状態 (水平 AFC・バースト PLL・Y/C 分離) を保持する。
GUI の「DVD-Video」を有効にすると、いま開いている入力 (テストパターン・画像・動画) をこの経路に通し、
プレイヤー出力をコンポジット / S 映像 / コンポーネント / ダイレクトから選べる。録画・書き出しも同じ経路を使う。
「レート制御」で目標ビットレートの代わりに固定 Q を選べる。Q を直接指定する非標準モードで、MPEG-1 / MPEG-2 の両方に適用される。
「ディスクの画面比」で 4:3 / 16:9 (アナモルフィック) を選べる。16:9 ディスクを 4:3 テレビで見たときの
レターボックスは、出力の「最終画面の縦横比」を 4:3、「変換方法」を縦横比を保つにすると再現できる。
B フレーム・フィールド動き補償を含む I/P/B の映像 ES を符号化し、コード順の並べ替えも行う。VOB/IFO のナビゲーション・音声は未実装 (映像 ES と接続経路のみ)。
1 フィールドの処理時間は CPU の並列度に大きく左右される。16 スレッドでは Direct 5 ms / Composite 9 ms 程度、
1 スレッドでは 20〜30 ms かかる。画素単位の重い処理 (RGB→YUV・プレイヤー出力・P フレームのフレーム予測動き探索) を
GPU で行う経路もあり、`dvd.gpu` で切り替える。B フレームとフィールド予測の探索は読み戻しの分だけ損なので
CPU の行並列に任せる。GPU は結果を CPU に読み戻すため強い CPU では CPU 版よりやや遅いが、
スレッド数の少ない環境では 2〜3 倍速い (RX 7600 + 1 スレッドで Direct 19.5 → 6.3 ms、Composite 28.4 → 16.1 ms)。
動き探索は行並列化済み。レート制御は 1 パスで、符号量のオーバーシュートはそのフレームを符号化し直さず
次のアンカーの q に反映する (再符号化によるフレーム時間の跳ねを避ける)。マクロブロック解析全体の並列化は今後の課題。

### LaserDisc (LD)

`crates/rarvs-ld` は LaserDisc (LaserVision) を CAV/CLV のディスク機構から受像機まで通す。番組領域の連続再生だけを対象にし、
回転数・半径・線速度から読み出し位置を求め、NTSC 8.1 MHz / PAL 7.1 MHz のビデオ FM、プリエンファシス、24-bit バイフェーズコード、
NTSC 40-bit FM コードとホワイトフラグを実際の波形として作る。ディスク上の Disc Rot・ゴミ・傷は固定座標の欠陥として生成し、
弦長と線速度からドロップアウトの長さを決め、DOC・TBE・TBC を経て受像機に渡す。音声 (AFM/CX/EFM) は作らず、音声モードは
ステータスコードにだけ反映する。数値は IEC 60857:1986 + Amd 2、IEC 60856:1986 + Amd 2 と金丸「レーザディスクの規格」に基づき、
GPL の ld-decode / videosynth のコードは使っていない。GUI の「LaserDisc (LD)」で有効にすると、いま開いている入力をこの経路に通す。

### 撮像管カメラ、字幕、文字放送

入力カメラには撮像管の残像・焼き付き・フレアなどのモデルを適用できる。VBI には EIA-608 クローズドキャプション、PAL WST / NTSC NABTS の文字多重と、日本の JTES 送出・受信モデルがある。
字幕・文字放送はアナログ経路の帯域やノイズの影響を受けるため、テープ通過後に読み取れない場合がある。

垂直同期のエミュレーションは未完成。現在の `Field` は有効映像ラインだけを保持し、垂直帰線区間や
垂直同期パルス列 (等化パルス・セレーションを含む) を信号として表現していない。「信号劣化」の
垂直同期ジッタは画像の上下移動として、レベル減衰と雑音は簡易なロック外れ判定として近似する。
垂直同期波形や実機の垂直ロック動作を再現するものではない。

### 画面の縦横比 (4:3 / 16:9)

すべての経路の最終映像は、出力の「最終画面の縦横比」で 4:3 / 16:9 に変換できる。
「引き伸ばす (アナモルフィック)」は 4:3 の画面を 16:9 テレビで見たときのように横へ引き伸ばし、
「縦横比を保つ」は元の形を保って余白を黒くする (16:9 素材を 4:3 で見たときのレターボックス、
4:3 素材を 16:9 で見たときのピラーボックス)。16:9 から 4:3 への逆変換も同じ設定で行える。
DVD-Video の 16:9 ディスクは「ディスクの画面比」を 16:9 にすると、この変換の入力が 16:9 になる。
プレビュー・録画・書き出しは同じ変換を通り、書き出しは変換後の縦横比を ffmpeg の `aspect` に反映する。

### インターレース解除

出力設定から Weave、Bob、片フィールド (even/odd を選んで片方だけを表示。縦解像度半分・約30fps)、Blending、Motion-adaptive Blending、Yadif (Yadifmod2)、QTGMC を選べる。
GUI の「出力 (インターレース解除)」には方式別の調整項目があり、Weave/Bob/Blending は前フィールド保持量や隣接ライン補間量、動き適応方式は動きしきい値・エッジ探索・時間合成、QTGMC風実装はブロックサイズ・探索半径・時間合成・シャープネスを調整できる。
QTGMC は **簡易版・未完成**。現状はブロック単位の動き補償とエッジ方向補間を組み合わせた試作で、
標準 QTGMC の全工程、高精度の多段動き推定、時間ノイズ除去、ソースマッチングは実装していない。
標準 QTGMC と同等の画質や動作を保証するものではない。

### MUSE (ハイビジョン)

GUI の「MUSE (ハイビジョン)」で有効にすると、VHS / NTSC の経路の代わりに `crates/rarvs-muse` の
MUSE エンコード → 伝送路 (帯域制限・白色雑音・利得誤差) → デコードを通す。Slang による GPU 経路を選べ、利用できない場合は CPU 経路に切り替わる。入力は処理格子 1122×1032 (16:9) に
合わせ、30 フレーム/s で扱う。CPU 経路では処理が重いため、プレビューは別スレッドで
処理して間のフレームを捨てる。GPU 経路の速度は GPU と設定による。動画の書き出しは全フレームを処理し、書き出し先を `.u16` にすると
MUSE 信号を museld の `muse-16` 形式で書き出す。MUSE のあいだは CRT シェーダー・スコープは使わない。

### W-VHS (ハイビジョン VTR)

GUI の「W-VHS (ハイビジョン VTR)」で有効にすると、`crates/rarvs-wvhs` の W-VHS HD モード (ハイビジョンを
フィールドの奇数・偶数ラインで 2 チャンネルに分け、TCI 信号にして 2 トラックへ FM 記録) の記録 → テープ → 再生を通す。
走行系 (ワウ・ジッタ・トラック間のスキュー)、トラックごとの TBC・CAL・ドロップアウト補償、ヘッドの目詰まり
(片トラックが読めないと縦の解像度が半分になり、Pb か Pr が消える)、テンポラル・エンファシスを扱う。
垂直ブランキングの DATA ライン (128 ビット NRZ) は、オプションで画面の上端に 1 行だけ出せる。
MUSE も有効なら MUSE の受信画を W-VHS で録る。CPU で 1 フレーム 15 ms 前後 (16 スレッド、1122×1032 の RGBA 出力まで)。詳細は `docs/wvhs-implementation-plan.md`。

## 実行

必要なもの: Rust, Node.js, ffmpeg (PATH 上、または環境変数 `VHS_FFMPEG`)

```powershell
npm install
npm run tauri dev
```

入力はテストパターン、カメラ (Windows は DirectShow、macOS は AVFoundation。OBS 仮想カメラも可)、ウィンドウ (Windows / macOS)、NDI、Spout、動画、静止画。
macOS (12.3 以降) では「システム設定 > プライバシーとセキュリティ」でカメラと画面収録の許可が要る (画面収録は許可したあとアプリを起動し直す)。ウィンドウはタイトルバーごと取り込み、音声は取り込まない。
カメラ・動画・ウィンドウの入力は「映像入力 (カメラ・動画)」のスケーリング方法で、引き伸ばし・アスペクト比を保つ (余白は黒)・オリジナルサイズ (画素数を維持) を選べる。変えると開いている入力を開き直す (動画は今の位置から)。
動画ファイルを開くと、映像はテープ経路に通し、音声はテープ音声トラックの処理 (リニア / Hi-Fi・ヒス・ワウフラッタなど) を通して既定の出力デバイスで鳴らす。録画中ならその音声も映像と一緒に記録する。
動画ファイルは画面下のシークバーと、再生 / 一時停止 / 先頭から再生のボタンで操作する (終わりまで再生すると止まる)。Space キーでも再生 / 一時停止できる。VHS のテープを通しているときは、一時停止がテープのスチルになり、映像を見ながらの早送り・巻き戻し (Shift+→ / Shift+←) も使える ([仕組みと資料](docs/vcr-trick-play.md))。一時停止中もパラメータの変更は画面に反映される。
スピーカーの音量は画面下とウィンドウ取り込みメニューのスライダーで変えられる (録音・書き出しの音声には掛からない)。
録画とオフライン書き出し (音声付き) は ffmpeg (libx264) で行う。

### NDI / Spout

処理した映像をほかのアプリへ送る (「外部出力」) ことも、ほかのアプリの映像を入力にする (「NDI / Spout」) こともできる。

| | 相手 | 音声 | 対応 OS | 必要なもの |
| --- | --- | --- | --- | --- |
| NDI | ネットワーク上の機器・アプリ | 入力 (Windows のみ)・出力 (Windows のみ) | Windows / macOS / Linux | NDI ランタイム ([NDI Tools](https://ndi.video/tools/) に含まれる) |
| Spout | 同じ PC のアプリ (同じ GPU) | なし | Windows | なし |

- NDI ランタイムは同梱していない。既定の場所にないときは、環境変数 `RARVS_NDI_LIB` にライブラリのフルパスを指定する
- 出力は既定で正方画素に直して送る (NTSC の 754×480 は 640×480)。「正方画素に直す」を切ると処理したままの画素で送り、NDI には縦横比の情報を付ける
- 送信元が消えると最後の絵のまま待ち、同じ名前で戻ると自動でつながる
- NDI® は Vizrt NDI AB の登録商標

### 表示モード

右パネルは「かんたん」(接続パッチベイと少数のつまみ) と「詳細」(全パラメータ) を切り替えられる。
既定はかんたんで、選んだモードは次回も使う。起動時のモードはコマンドラインでも指定できる
(指定したモードも次回以降の既定になる)。

| オプション | 起動するモード |
| --- | --- |
| `--simple` / `--mode=simple` / `--mode simple` | かんたん |
| `--detail` / `--mode=detail` / `--mode detail` | 詳細 |
| 指定なし | 前回選んだモード |

```powershell
npm run tauri dev -- -- --detail
# ビルド済みのバイナリなら: target/debug/rarvs-gui.exe --detail
```

### イマーシブモード

ツールバーの「イマーシブ」か F11 で、UI を隠して映像だけを全画面に出し、デッキのメニュー表示で操作する。
メニューはビデオデッキのキャラクタジェネレータのように再生出力 (コンポジット / S 映像) に重畳するので、
RF・受像機・CRT シェーダーの劣化を映像と一緒に受ける (録画にも映る)。文字は内蔵の VCR-JP フォント
(`crates/rarvs-composite/fonts/vcr-jp.ttf`、半角カナ対応) を SAA5050 風に斜めを補間して描く。

| キー | メニューなし | メニュー中 |
| --- | --- | --- |
| Enter / M | メニューを開く | 決定 (M は閉じる) |
| ↑ ↓ | トラッキング | 項目の選択 |
| ← → | | 値の変更 (Shift で 10 倍) |
| Esc / Backspace | 終了 (Esc) | 戻る |
| Space | 入力・カウンタを表示 | |
| F11 | 終了 | 終了 |

マウスはクリックでメニューの開閉、ホイールで選択。範囲のある値は Enter で既定値に戻る。

### 開発用

```powershell
cargo test -p rarvs-ntsc --release
cargo run -p rarvs-ntsc --release --example render -- --bench
cargo run -p rarvs-ntsc --release --example render -- input.png out.png [params.json] [fields] [pan_px]
# サンプル済みベースバンド・コンポジット (NTSC/PAL) → PNG
cargo run -p rarvs-ntsc --release --bin vhs-decode -- [--standard ntsc|pal] [--format s8|u8|s16le] [--upsample N | --sample-rate HZ] in.raw out.png
# このリポジトリの信号生成器で作った信号をデコードして動作確認
cargo run -p rarvs-ntsc --release --example composite_raw -- --fields 8 --format s8 --upsample 2 --pattern sample.raw
cargo run -p rarvs-ntsc --release --bin vhs-decode -- --format s8 --upsample 2 sample.raw decoded.png
# デッキのメニュー表示を重ねて確かめる (OSD マークアップ)
$env:VHS_MENU = '<pos=40,40><bg=black>ﾒﾆｭｰ MENU</bg>'; cargo run -p rarvs-ntsc --release --example render -- --pattern out.png
# 音声だけ: f32le / 48 kHz / ステレオを標準入出力で
ffmpeg -i in.mp4 -vn -ac 2 -ar 48000 -f f32le - | cargo run -p rarvs-ntsc --release --example audio -- [params.json] | ffmpeg -f f32le -ar 48000 -ac 2 -i - out.wav
```

`vhs-decode` はヘッダなしの PCM サンプル列を受け取り、受像機デコーダで復号した PNG を保存する。既定のサンプル形式は `s8`、入力レートは NTSC/PAL の 4fsc × 2 (NTSC 約 28.64 MS/s、PAL 約 35.47 MS/s)。別の入力レートは `--sample-rate` で Hz 指定し、`--ire-range LO:HI` で最小・最大コードに対応する IRE を指定する。入力の先頭はフィールド境界にそろえ、少なくとも 2 フィールドを含める。

この CLI の入力は**復調済みベースバンド・コンポジット**であり、VHS の FM-RF キャプチャを直接復調するものではない。FM-RF には別途 RF フロントエンドが必要。`--sample-rate` を使う場合のリサンプリングは線形補間なので、高品質な異なるレート間変換には外部で適切に帯域制限してから入力する。

### GPU 経路とレンダーホスト連携

`crates/rarvs-composite` はクリーンなコンポジット符号化→受像機復号と撮像管カメラを GPU に移植した試作で、Unity の GPU Composite 経路では同一フレームに処理する。この経路はテープ、RF、TBC、3D comb、再生 NR、デインターレース、キャプチャ、OSD を処理しない。

`rarvs-ffi` はシーンリニアな `float32 RGBA` を受け取り、フレーム間のテープ状態を保持する。Blender アドオンはレンダー結果と連番画像を VHS 化して PNG で書き出す。Unity パッケージには URP / HDRP 向けの非同期読み戻し経路があり、処理完了後のフレームを表示する。
`crates/rarvs-ofx` は OpenFX のフィルタで、DaVinci Resolve などの OFX ホストから同じテープ経路を使える。TV 方式・テープ形式・4 つの劣化つまみ・シード・入力の伝達関数を操作でき、全パラメータは `Params` JSON で上書きできる。シークや順序の飛びではテープ状態を作り直し、同じフレームの再描画はキャッシュする。ビルドと導入は [integrations/openfx/README.md](integrations/openfx/README.md) を参照。
導入方法と制約は [docs/render-hosts.md](docs/render-hosts.md) と [integrations/unity/README.md](integrations/unity/README.md) を参照。

## 今後

垂直同期波形の明示的なモデル化、標準 QTGMC 相当のデインターレース、DV ビットストリーム互換、GPU 経路へのテープ/RF等の追加は未実装または簡易モデルの範囲外。実装上の制約は各節と [docs](docs/) を参照。
