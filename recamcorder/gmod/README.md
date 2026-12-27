# reCamcorder for Garry's Mod

カムコーダーで撮っているように見せるアドオン。ゲーム画面をリアルタイムで RARVS のテープに通す。64 ビット版の Windows クライアント専用
(DLL を使うので Workshop では配れない)。D3D9 / D3D9Ex (Aero 拡張) のどちらでも動く。

## 導入

ゲームを終了してから実行する。

```powershell
powershell -ExecutionPolicy Bypass -File recamcorder\gmod\install.ps1
```

アプリ側を変えた後の更新は `update.ps1` (PowerShell 7) で行う。パラメータの一覧の作り直し、ビルド、検査、導入、導入後の照合を続けて行い、検査に落ちたら導入しない。
`-NoInstall` を付けると検査までで止まる。Node.js、Rust、uv が要る。

```powershell
pwsh -File recamcorder\gmod\update.ps1
```

`garrysmod/lua/bin/gmcl_recamcorder_win64.dll` と `garrysmod/addons/recamcorder` ができる。消すときはこの 2 つを削除する。
SSAO / SSGI は別のアドオン `garrysmod/addons/recam_ssao` として一緒に入る ([SSAO / SSGI](#ssao--ssgi))。

以前の RARVS という名前の版が入っていると、導入は止まる。`gmcl_rarvs_win64.dll` と `addons/rarvs` を先に削除する。
`data/rarvs` のパラメータファイルは、最初の起動で `data/recamcorder` に写される。
コンソール変数は名前が変わったので、設定は初期値に戻る (`rarvs_cam_*` → `recam_*`、`rarvs_mic*` → `recam_mic*`、テープの `rarvs_*` → `recam_tape_*`)。

## 使い方

スポーンメニューの Utilities → reCamcorder → VHS テープ (英語表示では VHS tape) で設定する。コンソールなら次のとおり。

| コマンド / 変数 | 内容 |
| --- | --- |
| `recam_tape_toggle` | 入 / 切 (`bind v recam_tape_toggle` のように割り当てられる) |
| `recam_stats` | 処理時間と枚数を表示 |
| `recam_tape_standard` | 0 NTSC、1 PAL |
| `recam_tape_format` | 0 VHS、1 S-VHS、2 Beta、3 Super Beta、4 Video8、5 Hi8、6 DV、7 Digital8、8 Betacam、9 Betacam SP、10 U-matic、11 U-matic SP、12 1-inch Type C、13 Hi8 XR、14 VHS-C、15 S-VHS-C |
| `recam_tape_wear` / `noise` / `shake` / `fade` | 劣化の強さ 0〜100 |
| `recam_tape_full` | 0 中央の 4:3 だけを記録 (既定)、1 画面全体を詰めて記録 |
| `recam_tape_hud` | 1 で HUD もテープに記録 |
| `recam_all_params` | 全パラメータの編集画面を開く |
| `recam_params` | `data/recamcorder/<名前>.json` の `rarvs_ntsc::Params` (一部の項目だけでよい) を上書きする |
| `recam_reload` | そのファイルを読み直す |

## 全パラメータ

「VHS テープ」の「全パラメータを開く」か `recam_all_params` で開く。RARVS アプリと同じ名前・範囲・説明の 472 項目を編集できる。

- 変更は `data/recamcorder/<recam_params>.json` に保存され、「VHS テープ」のスライダーより優先される。ファイルを選んでいなければ `custom` を作る
- 今の設定では効かない項目は灰色になる (値は変えられる)。条件はアプリと同じで、ディスクとカムコーダーの表示の分だけ `recam_active.lua` で足している
- 変えた項目は橙色になり、行の右の矢印で元に戻る。一覧の先頭の「★ 変更したもの」で変更だけを見られる
- 下に 1 フィールドの処理時間が出る。16.7 ms (PAL は 20 ms) を超えると映像が遅れる
- LaserDisc・CED・DVD-Video・Video CD を有効にするとテープの代わりにそのプレイヤーを通る。この間、カムコーダーの画面表示は出ない
- アプリ側の処理である MUSE、W-VHS、CRT、入力ソース、デッキの操作、最終画面の縦横比、DVD の GPU 処理、音声ファイルの書き出し設定は含まない

一覧と灰色にする条件はアプリの定義 (`src/lib/params.ts` と `src/lib/i18n`) から作る。アプリの項目を変えたら作り直す。

```powershell
node --disable-warning=ExperimentalWarning recamcorder/gmod/generate-params.mjs
```

灰色の条件がアプリや実際の映像と合っているかは次で調べる。

```powershell
cargo build -p recam-core --example active --profile gmod
```

```powershell
uv run --no-project --with lupa recamcorder/gmod/check-active.py
```

## カムコーダー

Weapons → reCamcorder → reCamcorder (`weapon_recamcorder`)。手に持っている間だけ、画面がファインダーの映像になる。既定ではテープを通る (`recam_picture`)。

| 操作 | 内容 |
| --- | --- |
| 左クリック | REC / STBY (テープカウンタが動くだけで、ファイルには録画しない) |
| 右クリックを押す | ズームイン |
| リロードを押す | ズームアウト |
| E + 左クリック | ライトの入 / 切 |
| E + 右クリック | 手振れ補正の入 / 切 |
| E + リロード | ナイトビジョンの入 / 切 |
| E + ホイール | ピントリングを回す (上で遠く、下で近く)。回すとマニュアルフォーカスになる |

設定は Utilities → reCamcorder → カムコーダー (Camcorder)。

| 変数 | 内容 |
| --- | --- |
| `recam_picture` | 映す絵。0 テープに録画した映像 (既定)、1 ファインダー (カメラの映像そのまま)、2 映像出力 (カメラをテレビにつないだ映像。コンポジットの色にじみやドット妨害は出る)。1 と 2 は録画せず、REC の表示とカウンタだけが動く。音もテープを通らない |
| `recam_shake` | 手ブレの強さ 0〜200 % |
| `recam_shock` | 衝撃によるテープの乱れ 0〜200 %。0 でなし |
| `recam_shock_time` | 衝撃による乱れが残る時間 10〜1000 %。100 (既定) で最大 1.5 秒ほど |
| `recam_steady` | 1 で手振れ補正 (既定)。`recam_steady_toggle` で切り替え |
| `recam_zoom` | 望遠端の倍率 1〜40 |
| `recam_digital_zoom` | 望遠端の先のデジタルズーム 1〜20 倍。1 でなし (既定) |
| `recam_fov` | 広角端の画角 30〜100° |
| `recam_osd` | 0 表示なし (全パラメータの「OSD」を有効にしていればそちらが出る)、1 下の項目のうち選んだもの (既定)、2 日時だけ、3 自分で書いた内容 |
| `recam_osd_battery` / `counter` / `tape` / `steady` / `af` / `modes` / `iris` / `zoom` / `date` | `recam_osd 1` で出す項目。順に、電池、REC とカウンタ、テープの残り、手振れ補正、ピントを探している印とマニュアルフォーカス、ナイトビジョン・ライト・絞り・スポット測光、絞りを変えた直後の値、ズームの目盛り、日時。既定はすべて 1 |
| `recam_osd_language` | 表示の言語。0 ゲームのメニューの言語に合わせる (既定)、1 英語、2 日本語 (半角カナ) |
| `recam_osd_edit` | 表示の内容を書くウィンドウを開き、`recam_osd 3` にする (コマンド) |
| `recam_tape` / `battery` | テープの長さと電池の持ち 5〜480 分 |
| `recam_clock` | 0 PC の時計、1 設定した日時から進む、2 設定した日時で止める |
| `recam_year` / `month` / `day` / `hour` / `minute` | 設定する日時。変えた時点から進み始め、ゲームを起動し直すと設定した日時に戻る |
| `recam_now` | 今の日時を上の設定に入れる (コマンド) |
| `recam_stamp` | 0 時刻と日付、1 日付だけ、2 時刻だけ |
| `recam_date_format` | 0 `OCT. 31 1998` (表示が日本語なら `1998年10月31日`)、1 `1998.10.31`、2 `31.10.1998`、3 `1998.10.31 21:34` (日付と時刻を 1 行に並べる)、4 同じものを日付、時刻の順に 2 行で出す。3 と 4 はいつも 24 時間表示 |
| `recam_24h` / `seconds` | 1 で 24 時間表示 / 秒も出す |

画面表示は RARVS の OSD (`rarvs_composite::osd`) が描く。日時はテープに記録されて劣化を受け、
REC・カウンタ・電池・テープ残量・ズームはテープの後のコンポジット信号に重ねる。バッテリーとテープの残量はシミュレーション。

`recam_osd 3` の内容は `data/recamcorder/osd.txt` (テープの後に重ねる) と `osd_tape.txt` (テープに録画される) に入る。`recam_osd_edit` のウィンドウで書くと、すぐ画面に出る。
書式は RARVS の OSD と同じで、`<pos=x,y>` は 754×480 の画面での位置。`{counter}` のような言葉はカムコーダーの今の値に置き換わる。使える言葉はウィンドウと `core/src/camera/display.rs` の先頭にある。
中身が空の言葉だけの行は詰められる。たとえば次の `LIGHT` と絞りは、使っている間だけ上から順に並ぶ。

```text
<pos=56,40>{mode}  {counter}
<pos=698,40><align=right>CAM 1  {zoom_x}
<pos=56,72><align=left>
{light}
{iris}
```

### オートフォーカス

カメラと同じく距離は知らず、映像の鮮鋭さだけを見て合わせる。見るのは画面の中央 (スポット、既定) か画面全体。画面全体では、画面の多くを占める物に合いやすい。被写体が変わるとレンズを動かし、行き過ぎてから戻って止まる。
望遠・暗い場所・空では迷いやすく、近すぎる物 (広角 10 cm、望遠 80 cm より手前) には合わない。ボケは画素ごとの深度から計算し、テープに記録される前の映像に掛かる。
形は絞り羽根の枚数 (`recam_iris_blades`) で変わる。既定は L 字の羽根 2 枚の絞りと同じひし形で、Sony DCR-TRV20 の写真から測った (縦長で、右の角だけ切れている)。絞りが開いているときは上下の角が少し丸く、明るい所で絞られると尖る。
ピントを探している間だけ、電池の下に AF アイコンが点滅する。

マニュアルフォーカスに切り替えると、その時のピントで止まり、リングを回すまで動かない。その間は電池の下に MF と出て、回した直後の 2 秒は中央に FOCUS 1.2m のように距離が出る。
望遠ほどピントの合う範囲が浅いので、リング 1 目盛りで動く距離も細かくなる。オートフォーカスに戻すのは `recam_mf 0` か `recam_mf_toggle`。

| 変数 | 内容 |
| --- | --- |
| `recam_af` | 1 でピントとボケのシミュレーション (既定)、0 で全体にピントが合う |
| `recam_af_speed` | オートフォーカスの速さ 10〜500 %、既定 100。被写体が変わったことに気付くまでの時間も一緒に変わる |
| `recam_mf` | 1 でマニュアルフォーカス。`recam_mf_toggle` で切り替え |
| `+recam_focus_near` / `+recam_focus_far` | 押している間ピントリングを回す (コマンド。`bind` でキーに割り当てられる)。回すとマニュアルフォーカスになる |
| `recam_af_whole` | ピントを測る範囲。0 スポット (中央、既定)、1 画面全体 |
| `recam_af_blur` | ボケの強さ 0〜200 % |
| `recam_af_hunt` | 何もなくても迷う頻度 0〜300 % |
| `recam_focus` | ピントを合わせ直す。マニュアルフォーカスでは、一度だけオートフォーカスで合わせてそこに留まる (コマンド。`bind f recam_focus` のように割り当てられる) |

シェーダー (`shaders/*.hlsl`) を変えたら作り直す。ゲームは名前でシェーダーを覚えるので、起動し直すと反映される。

```powershell
python recamcorder/gmod/build-shader.py
```

### 衝撃

高い所からの着地、衝突、ダメージ、爆風でテープがドラムから浮き、録画した映像が一瞬乱れる。強い衝撃ほど長く、最大で 1.5 秒ほど残る。残る時間は `recam_shock_time` で変えられる。その場のジャンプでは乱れない。
アナログのテープは砂嵐の帯と横揺れ、DV と Digital8 はブロックの乱れになる。`recam_picture` が 0 のときだけ出る。音は乱れない。

### 手振れ補正

電子式の補正。カメラの回転を検出し、映像を逆向きにずらして打ち消す。ずらせる範囲は画角の 4 % なので、大きく振ると追いつかずに引きずり、止めた後も少し流れる。
補正中は、センサーのうち記録に使う範囲が動く。レンズの汚れとゴーストはレンズに付いて回るので、補正した分だけ画面の上を逆向きに動く。補正を切ると止まる。
傾き (ロール) と上下の移動は補正しない。電池の下のアイコンが入 / 切で変わる。

### レンズと露出

歪みと周辺減光は広角側で強い。露出は撮れた映像の明るさを見て動き、暗い所では増感してノイズが増える。
ノイズはテープに渡す映像に縮めた後で加えるので、画面の解像度によらず同じ粗さになる。
絞りを手動にすると、ボケの大きさと形が変わる。自動露出が入っていれば、暗くなった分は増感 (最大 24 dB、ノイズが増える) で、明るすぎる分は速いシャッター (モーションブラーが減る) で補う。
自動露出を切ると補わないので、明るさも絞りで決まる。ナイトビジョンでは常に開放になる。
モーションブラーは、シャッターが開いている間のカメラの向き・位置・画角の変化と、画素ごとの深度から計算する。フレームレートが変わっても長さは変わらない。
自分で動く物 (人、乗り物、物体) は、動きの大きい 8 個までを箱として扱う。手足や車輪など、物の中だけの動きにはブラーが付かない。
カムコーダーを使っている間、ゲーム標準のモーションブラーは切れる。

ゲームの画面は 8 bit で、白より明るい光は描いた時点で切り捨てられる。カムコーダーを使っている間は、録画の露出より暗い目盛り (既定は 1/8) でシーンを描かせ、レンズの段で元に戻す。
これで白の 8 倍までの光が残り、グレア・スミア・ボケ・モーションブラーがその強さで決まる。絞ると白飛びの中身も戻る。
ランプやスプライトの多くは、ゲームの中では白までの明るさしかない。そこで、ゲームの白に届いた光は強い光とみなし、白を超えた分はその上に足す。
この間、ゲームの自動露出は止まり、カムコーダーの露出だけが働く。効いているかは `recam_stats` で分かる。
HDR のマップで、ゲームの HDR が有効なときだけ使える。それ以外とナイトビジョンでは、今までどおり白飛びした映像から推測する (モーションブラーは推測せず、映像の明るさのまま伸ばす)。
`RenderScreenspaceEffects` で絵を加工するほかのアドオンや、マップの色補正は、暗い絵を受け取るため見え方が変わることがある。

| 変数 | 内容 |
| --- | --- |
| `recam_exposure` | 1 で自動露出 (既定) |
| `recam_ae_whole` | 明るさを測る範囲。0 スポット (中央の縦横 1/5)、1 画面全体 (既定)。ナイトビジョンにも効く。スポットのときは画面に SPOT AE と出る |
| `recam_iris` | 絞りの F 値。1.6 (開放) 〜 22、0 で自動 (既定)。手動のときは画面の左に F2.8 のように出る。変えた直後の 2 秒は中央にも IRIS F2.8、自動に戻すと IRIS AUTO と出る |
| `recam_iris_blades` | 絞り羽根の枚数 2〜12。ボケとグレアの形が変わる。2 はカムコーダーのひし形 (既定)、3 以上は枚数と同じ数の角を持つ正多角形。開放では丸く、絞ると角が出る |
| `recam_iris_close` / `recam_iris_open` | 絞りを 1 段ずつ閉じる / 開くコマンド。`bind` でキーに割り当てられる |
| `recam_hdr` | 白より明るい光を何段分残すか。0 残さない、1〜4 で白の 2・4・8・16 倍まで。既定 3。大きいほど暗い所の階調が粗くなる |
| `recam_distortion` / `vignette` | 歪み / 周辺減光の強さ % |
| `recam_glare` | グレア (強い光の周りに広がる、丸みのある、絞りの形の光) 0〜300 % |
| `recam_glare_knee` | グレア、レンズフレア、汚れの光り方のニー 0〜100 %、既定 70。白のどれだけ下から緩やかに出始めるか。0 は白だけに急に出て、100 は黒のすぐ上から少しずつ出る。フレアと汚れは、グレアの 3/4 の幅で効く |
| `recam_flare` | レンズフレア (太陽や強い光のゴースト) 0〜300 %。画面の中心を挟んで光の反対側に、絞りの形で並ぶ。太陽は、画面のすぐ外にあっても出る |
| `recam_dirt` | レンズの汚れ (ほこり、細かい傷、皮脂) 0〜300 %。光を遮って暗い染みになり、強い光が当たると光る。絞るか広角にすると、形がはっきりする |
| `recam_ccd_smear` | スミア (強い光から上下に伸びる CCD の帯) 0〜300 % |
| `recam_ccd_smear_threshold` | スミアが出始める明るさ。ゲームの白に対する光の量 0〜800 %、既定 90。低いほど暗い物にも出る。100 以上では白を超えた光だけに出る。残る光の上限 (`recam_hdr` 3 で録画の白の 8 倍) より上は出ず、`recam_hdr` が効かないときは 100 以上で消える |
| `recam_ccd_smear_length` | スミアが上下それぞれに伸びる長さ。画面の高さの 1〜100 %、既定 20 |
| `recam_motion_blur` | モーションブラー 0〜400 %。100 は実機と同じ 1/60 秒、200 は 1/30 秒のシャッター |
| `recam_breathing` | ピントを動かしたときの画角の変化 0〜300 % |

### SSAO / SSGI

面どうしが近い所に付く影 (SSAO) と、面の色が近くの面に移る照り返し (SSGI)。どちらも画面に映っている物だけから計算する。
DLL も reCamcorder も使わない独立したアドオン (`ssao/`) で、これだけでも動く。reCamcorder があるときは、既定ではカムコーダー越しの映像にだけ、レンズより前に掛かる。
設定は Utilities → reCamcorder → SSAO / SSGI。

これだけを入れるときは次のとおり (ビルド不要)。

```powershell
powershell -ExecutionPolicy Bypass -File recamcorder\gmod\install.ps1 -OnlySsao
```

| 変数 | 内容 |
| --- | --- |
| `recam_ssao` | 0 使わない、1 カムコーダーのときだけ (既定。reCamcorder がなければ常に)、2 常に。SSGI もこれに従う |
| `recam_ssao_strength` | 影の強さ 0〜300 %、既定 100 |
| `recam_ssao_radius` | 影の届く距離 4〜200 ユニット、既定 48 (約 0.9 m) |
| `recam_ssao_full` | 1 で全画素で探す。0 (既定) は縦横半分で探し、元の解像度に戻す。見た目の差は小さい |
| `recam_ssgi` | 照り返しの強さ 0〜300 %。0 でなし (既定) |
| `recam_ssgi_radius` | 照り返しの届く距離 16〜600 ユニット、既定 160 |
| `recam_ssao_late` | 1 でシーンの最後に掛ける。既定の 0 では、ガラス・煙・手に持った武器を描く前に掛けるので、それらに影が乗らない |
| `recam_ssao_show` | 確認用。1 影だけ、2 照り返しだけを表示 |

- 画面の外や物の裏にある面は見えないので、画面の端では影や照り返しが変わる
- 光の当たり方は区別しないので、日なたの隅も暗くなる。マップの照明にはもともと照り返しが焼き込まれているため、SSGI はその上に足される
- 手に持った武器も深度に入るので、一人称では 64 ユニットより近い物は影も照り返しも作らない (カムコーダー越しでは近い物も作る)
- 霧の中では薄くなり、4000 ユニット先までに消える

画面ごとに、深度から面の向きを求め、点の周りの水平線を探して見える空の割合を計算する (GTAO)。水平線を持ち上げた面の色が、隠した分だけ届く光になる。

電球色のライトをレンズの横で点ける。約 10 m まで届き、暗い所のオートフォーカスも助ける。点けている間は電池が 1.8 倍の速さで減り、画面に LIGHT と出る。
明かりは自分の画面だけに映り、ほかのプレイヤーには見えない。

| 変数 | 内容 |
| --- | --- |
| `recam_light` | 1 で点灯。`recam_light_toggle` で切り替え |
| `recam_light_power` | 明るさ 0〜200 % |

### ナイトビジョン

赤外線フィルターを外したセンサーと赤外ライト。明るさは自動で調整し、暗いほど感度とノイズが上がる。昼間は絞りきれずに白く飛ぶ。
ライトは自分の画面だけに映り、約 13 m まで届く。使っている間、アイコンと NIGHTVISION の文字が出る。

| 変数 | 内容 |
| --- | --- |
| `recam_night` | 1 で有効 (既定は 0)。`recam_night_toggle` で切り替え |
| `recam_night_lamp` | 赤外ライトの強さ 0〜200 %。0 で消灯 |
| `recam_night_gain` | 最大感度 10〜300 % |
| `recam_night_noise` | ノイズ 0〜200 % |

### 3D モデル

ほかの人や三人称から見えるカムコーダー。右手はベルトの中、左手は本体の底に来るよう、プレイヤーモデルの腕と指を `recam_hold.lua` が曲げる。
標準の骨格 (`ValveBiped`) を持つモデルなら体格が違っても合う。

モデルは [Mid 2010s Digital Camcorder](https://sketchfab.com/3d-models/mid-2010s-digital-camcorder-ba40e649fc914030bcf3298bcd7b7f32)
(作者 [jmadden64](https://sketchfab.com/jmadden64)、[CC BY 4.0](http://creativecommons.org/licenses/by/4.0/))。
Source 形式への変換にあたり、大きさを 1.35 倍にし、手が入るようベルトを外へ広げ、前面のガラスを省き、材質を 1 枚の色見本にまとめた。
元のファイルは `model/camcorder.glb`。変えたら作り直す。

```powershell
uv run --no-project --with numpy python recamcorder/gmod/build-model.py
```

### マイク

カムコーダーを持っている間は、ゲームの音も内蔵マイクで録った音になる。設定は Utilities → reCamcorder → カムコーダーの下のほう。

| 変数 | 内容 |
| --- | --- |
| `recam_mic` | 1 でマイクを通す (既定)、0 で元の音 |
| `recam_mic_wind` | 風切り音 0〜200 %。速く動くほど強く、屋外では立ち止まっていても少し入る |
| `recam_mic_clip` | 音割れ 0〜200 % |
| `recam_mic_handling` | 足音・着地・REC ボタンの振動とズームのモーター音 0〜200 % |
| `recam_mic_hiss` | マイクのヒス 0〜200 % |
| `recam_mic_tape` | 1 でテープの音声トラックにも通す。`recam_picture` が 0 のときだけ効く (方式と劣化は VHS tape の設定に従う) |

音は「モノラル化 → 風と振動を加える → カプセルの飽和 → 狭い帯域 → ヒス → 自動録音レベル → クリップ → テープ」の順に通る。
ズームのモーター音は、実際のビデオカメラを本体のマイクで録ったものから取り出した (`recamcorder/core/assets/zoom-motor.py`)。
速さと音量はズームの速度に合わせて変わる。
自動録音レベルは下がるのが遅いので急な大音量は割れ、静かになるとヒスと環境音が持ち上がる。ゲームの音量設定はその後に掛かる。

## しくみ

1. Lua (`addon/lua/autorun/client/recam.lua`) が画面を 754×480 (PAL は 768×576) の入力用ターゲットに縮小する
2. DLL (`recamcorder/gmod/src`) は `SetRenderTarget` を監視し、入力用ターゲットの描画が終わったところで待たずに読み戻す。
   マルチコア描画でもデバイスを持つスレッドの上で動く
3. 別スレッドがフィールド周波数 (59.94 / 50 Hz) で `Pipeline` を回す。ゲームの fps には左右されない
4. 最新の結果を出力用ターゲットに書き込み、Lua が画面に描く

入力用と出力用は大きさで見分ける (出力用は縦横 4 画素大きい)。
音は WASAPI の `IAudioRenderClient::GetBuffer` / `ReleaseBuffer` を監視し、出ていく直前のサンプルを書き換える。
エンジンの音 (DirectSound) も Lua の `sound.PlayFile` (BASS) も最後はここを通る。処理は音声スレッドで行い、ゲームのスレッドは使わない。

DLL はフックを残すため、ゲームを終了するまでアンロードされない。

カムコーダーの動き (ズーム、手ブレ、AF、露出、表示) は [`recamcorder/core`](../core) が計算し、Lua はゲームの状態を渡して結果を描く。
この版で使えない機能は [reCamcorder の説明](../README.md) にある。

## 確認

`check-lua.py` は、ゲームと DLL の代わりを置いてアドオンの Lua を動かす。`lens` は、レンズとノイズのシェーダーを D3D9 で画像に掛ける。`ssao` は、画像と深度に SSAO / SSGI を掛けて処理時間も出す。`shock` は、衝撃を受けたテープの映像を書き出す。

```powershell
uv run --no-project --with lupa recamcorder/gmod/check-lua.py
```

```powershell
cargo run -p recam-gmod --example lens --profile gmod -- in.png out.png
```

```powershell
cargo run -p recam-gmod --example ssao --profile gmod -- in.png depth.bin out.png 75
```

```powershell
cargo run -p recam-core --example bench --profile gmod
```

```powershell
cargo run -p recam-gmod --example mock_host --profile gmod -- out.png ex
```

```powershell
cargo run -p recam-gmod --example mock_audio --features tap --profile gmod -- <出力フォルダ>
```

`mock_audio` は DirectSound で音を鳴らし、マイクの前後の波形 (48 kHz の f32) を書き出す。`mic_wav` はマイクだけを決まった場面で WAV にする。
`sweep` は全パラメータを端の値にして、落ちるもの・重いもの・映像が変わらないものを調べる。
`bench` はスレッド数ごとの処理時間、`mock_host` はゲームの代わりの D3D9 ウィンドウでの往復 (`ex` なしは通常の D3D9)。

### レンズの汚れの素材

`addon/materials/recamcorder/dirt.vtf` は、ambientCG.com の [Fingerprints 002](https://ambientcg.com/a/Fingerprints002) と [Surface Imperfections 013](https://ambientcg.com/a/SurfaceImperfections013) から作った。どちらも CC0 1.0。
作り直すときは、両方の `1K-JPG` の zip を 1 つのフォルダに置いて次を実行する。

```powershell
uv run --no-project --with numpy --with opencv-python-headless python recamcorder/gmod/build-dirt.py <フォルダ>
```
