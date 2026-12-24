# 移行手順 (ffmpeg 内蔵・設定メニュー追加)

既存のバージョンから、ffmpeg を内蔵するバージョンへ移るときの手順です。

## 変更点の概要

| 項目 | 以前 | 今回 |
| --- | --- | --- |
| ffmpeg | PATH 上、または環境変数 `VHS_FFMPEG` | アプリに内蔵 (ffmpeg / ffprobe を実行ファイルの隣に同梱) |
| ffmpeg の場所の変更 | 環境変数のみ | 設定メニューから選べる |
| ツールバー「グラフ」 | あり | 「設定」に統合 (時系列の表示・更新間隔はここへ移動) |

## ffmpeg の探索順

1. 設定メニューで選んだパス
2. 環境変数 `VHS_FFMPEG`
3. 同梱の ffmpeg (実行ファイルと同じフォルダー)
4. PATH 上の `ffmpeg`

ffprobe は、使う ffmpeg と同じフォルダーのものを使います。選んだフォルダーに ffprobe が無いときは、長さの取得に ffmpeg の出力を使います。

## 利用者の方

- インストールし直すだけで動きます。ffmpeg を別に入れる必要はありません。
- これまでの `VHS_FFMPEG` は、そのまま使えます。設定メニューで選んだパスのほうが優先されます。
- 別の ffmpeg を使うには、ツールバーの「設定」→「ffmpeg を選ぶ…」で実行ファイルを選びます。「既定に戻す」で内蔵に戻ります。
- 選んだパスはブラウザー側の保存領域 (localStorage のキー `vhs-ffmpeg-path`) に残ります。
- 更新間隔と時系列の表示の設定は以前のままです (キー `vhs-perf-interval` は変わっていません)。操作する場所だけが「グラフ」から「設定」に変わりました。

## 開発者の方

1. 最新のコードを取得します。
2. 依存を入れ直します。`ffmpeg-static` / `ffprobe-static` は使わなくなったので、承認の設定は不要です。

   ```powershell
   npm install
   ```

3. 同梱用のバイナリーを用意します。`src-tauri/binaries/` に `ffmpeg-<target triple>[.exe]` と `ffprobe-<target triple>[.exe]` ができます。

   ```powershell
   npm run prepare:ffmpeg
   ```

4. 通常どおり `npm run tauri dev` / `npm run tauri build` を実行します。この手順は `beforeDevCommand` / `beforeBuildCommand` からも自動で呼ばれます。

### 注意

- `src-tauri/binaries/` は Git に含めません (`.gitignore` 済み)。
- `externalBin` のファイルが無いと、`cargo build` / `cargo check` / `cargo test` も失敗します。クローン直後や `npm ci` の後は、先に `npm run prepare:ffmpeg` を実行してください。
- 別のターゲット向けにビルドするときは、環境変数 `TAURI_ENV_TARGET_TRIPLE` を設定します。未設定なら `rustc -vV` のホストが使われます。
- バイナリーは配置済みなら取り直されません。スクリプトの版を変えたときは `src-tauri/binaries/` を消してから再実行します。
- CI (GitHub Actions) は `npm ci` の後に `tauri build` を実行し、その中で GitHub から取得します。

## LGPL 版 ffmpeg と映像コーデック

- 同梱するのは [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) の `lgpl` ビルドです。libx264 などの GPL ライブラリを含みません。
- そのため録画・書き出しの既定の映像コーデックを **H.264 から AV1 (libsvtav1)** に変えました。出力は mp4 コンテナーのままです。AV1 は再生できるプレーヤーが限られます。
- H.264 で書き出したいときは、設定メニューで libx264 入りの ffmpeg を選び、「映像コーデック」を H.264 にします。選んだ ffmpeg に libx264 があるときだけ、この選択肢が有効になります (設定メニューを開くたびに調べます)。H.264 を選んでいても libx264 が無い ffmpeg では、AV1 で録画します。GPL 版を自分で用意して使うぶんには、アプリのライセンスには影響しません。
- 取得は `scripts/prepare-ffmpeg.mjs` が行います。日付付きのリリースに固定し、スクリプトに書いた SHA-256 で検証します (`latest` は作り直しの間 404 になるため使いません)。固定した月末のリリースは 2 年間残ります。更新の手順はスクリプトの冒頭にあります。対応は Windows と Linux (x64 / arm64) です。
- **macOS には LGPL の配布元が無いので同梱しません。** PATH 上か Homebrew / MacPorts の標準の場所にある ffmpeg か、設定で選んだ ffmpeg を使います。`externalBin` は `tauri.windows.conf.json` と `tauri.linux.conf.json` にだけ書いてあります。
- 配布するときは、LGPL の表記 (ffmpeg の入手元とライセンス) をアプリや配布物に載せてください。
- 同梱ビルドに libsvtav1 が入っていることは、取得後に `ffmpeg -encoders` で確認してください。
