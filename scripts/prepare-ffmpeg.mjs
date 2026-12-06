// ビルド時に ffmpeg / ffprobe を src-tauri/binaries へ用意する (Tauri の externalBin 用)。
// 実体は npm パッケージ ffmpeg-static / ffprobe-static から取り、`<名前>-<ターゲットtriple>[.exe]` で置く。
// Tauri はビルドのときに実行ファイルの隣へ `ffmpeg[.exe]` / `ffprobe[.exe]` として同梱する。
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "src-tauri", "binaries");

const triple =
  process.env.TAURI_ENV_TARGET_TRIPLE ||
  /host:\s*(\S+)/.exec(execSync("rustc -vV", { encoding: "utf8" }))?.[1];
if (!triple) throw new Error("ターゲット triple を取得できません");
const ext = triple.includes("windows") ? ".exe" : "";

const sources = {
  ffmpeg: () => require("ffmpeg-static"),
  ffprobe: () => require("ffprobe-static").path,
};

mkdirSync(outDir, { recursive: true });
for (const [name, find] of Object.entries(sources)) {
  const dest = join(outDir, `${name}-${triple}${ext}`);
  if (existsSync(dest)) continue;
  const src = find();
  if (!src || !existsSync(src)) {
    throw new Error(`${name} の実体が見つかりません (ffmpeg-static のインストールスクリプトを許可して npm install してください: npm install-scripts approve ffmpeg-static): ${src}`);
  }
  copyFileSync(src, dest);
  console.log(`${name}: ${dest}`);
}
