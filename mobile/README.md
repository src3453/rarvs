# rarvs camera (Android)

カメラの映像を VHS の信号シミュレータに通して表示・録画するアプリ。

- `android/`: Kotlin + CameraX。信号処理は `crates/rarvs-mobile` (JNI)
- `drawer/`: MENU で開くパラメータのドロワー。デスクトップ版の `src/lib/params.ts` を使う

カメラを傾ける、または映像をスワイプすると画が乱れる。
STATS で FPS・フレーム時間・段階ごとの処理時間 (ms) を重ねて表示する (録画には入らない)。
MUSE・W-VHS・DVD・LD・VCD・CRT シェーダーと外部フォントには未対応。

## ビルド

必要なもの: JDK 17 以上、Android SDK (platform 35)、NDK 29.0.14206865、
`rustup target add aarch64-linux-android x86_64-linux-android`、リポジトリ直下で `npm install`。

```sh
cd mobile/android
./gradlew installDebug   # Rust ライブラリとドロワーも一緒にビルドする
```

SDK の場所は `ANDROID_HOME` か `local.properties` の `sdk.dir` で指定する。
