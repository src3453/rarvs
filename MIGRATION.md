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
2. `ffmpeg-static` のインストールスクリプトを許可します (npm がスクリプトを止める設定のとき)。

   ```powershell
   npm install-scripts approve ffmpeg-static
   ```

3. 依存を入れ直します。`ffmpeg-static` が既に入っていてスクリプトが走らなかったときは、`npm rebuild ffmpeg-static` を実行します。

   ```powershell
   npm install
   ```

4. 同梱用のバイナリーを用意します。`src-tauri/binaries/` に `ffmpeg-<target triple>[.exe]` と `ffprobe-<target triple>[.exe]` ができます。

   ```powershell
   npm run prepare:ffmpeg
   ```

5. 通常どおり `npm run tauri dev` / `npm run tauri build` を実行します。この手順は `beforeDevCommand` / `beforeBuildCommand` からも自動で呼ばれます。

### 注意

- `src-tauri/binaries/` は Git に含めません (`.gitignore` 済み)。
- `externalBin` のファイルが無いと、`cargo build` / `cargo check` / `cargo test` も失敗します。クローン直後や `npm ci` の後は、先に `npm run prepare:ffmpeg` を実行してください。
- 別のターゲット向けにビルドするときは、環境変数 `TAURI_ENV_TARGET_TRIPLE` を設定します。未設定なら `rustc -vV` のホストが使われます。
- バイナリーは配置済みなら取り直されません。更新するときは `src-tauri/binaries/` を消してから再実行します。
- CI (GitHub Actions) は `npm ci` の後に `tauri build` を実行するので、ffmpeg-static のスクリプトを許可しておく必要があります。npm の設定でスクリプトを止めている場合は、`package.json` の許可設定をコミットしてください。

## 同梱バイナリーのライセンス

`ffmpeg-static` / `ffprobe-static` が配る ffmpeg は、GPL を含むビルドです。配布するときは、各パッケージのライセンス表記に従ってください。
