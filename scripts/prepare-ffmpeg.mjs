// ビルド時に LGPL 版の ffmpeg / ffprobe を src-tauri/binaries へ用意する (Tauri の externalBin 用)。
// BtbN/FFmpeg-Builds の `*-lgpl` ビルド (libx264 などの GPL ライブラリを含まない) を取得し、
// 下に書いた SHA-256 で検証してから `<名前>-<ターゲットtriple>[.exe]` として置く。
// ライセンスの文面も `ffmpeg-LICENSE.txt` として置く (reVHS の配布物に入れる。scripts/package-revhs.mjs)。
// `latest` は毎日作り直され、その間はファイルが消えて 404 になるので、日付付きのリリースに固定する。
// 月末のビルドは 2 年間、ほかは 14 日間だけ残る。更新するときは月末のものを選び、
// リリースの checksums.sha256 から `*-lgpl.zip` と `*-lgpl.tar.xz` の値を写す。
// 対応は Windows / Linux (x64, arm64)。macOS には LGPL の配布元が無いので同梱しない (PATH 上の ffmpeg を使う)。
import { execFileSync, execSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "src-tauri", "binaries");
const RELEASE = "autobuild-2026-11-30-12-45";
const VERSION = "N-129410-g7deb6639f9";
const SHA256 = {
  win64: "b63089a6e0f4f5d15f5e7f84b230277dedbe1d5db23f0ab0b21200589ce58237",
  winarm64: "7dd0f81049fa503032bf023df39bf994c803db22c0ac94d6818f6124d99ca557",
  linux64: "0b657db17dd40917b19e8cf79a5c8808f15f1d9c21150d731df4fd9bb6ecba8b",
  linuxarm64: "ec1a54062d3a9e0b7ac4ce8955292ad555a7b279b3c4ceb576784339630de9b3",
};
const BASE = process.env.FFMPEG_BUILDS_URL || `https://github.com/BtbN/FFmpeg-Builds/releases/download/${RELEASE}`;

const triple =
  process.env.TAURI_ENV_TARGET_TRIPLE ||
  /host:\s*(\S+)/.exec(execSync("rustc -vV", { encoding: "utf8" }))?.[1];
if (!triple) throw new Error("ターゲット triple を取得できません");

const targets = {
  "x86_64-pc-windows-msvc": "win64",
  "aarch64-pc-windows-msvc": "winarm64",
  "x86_64-unknown-linux-gnu": "linux64",
  "aarch64-unknown-linux-gnu": "linuxarm64",
};
const platform = targets[triple];
if (!platform) {
  console.log(`${triple}: 同梱する LGPL 版 ffmpeg が無いので省略します (PATH 上の ffmpeg を使います)`);
  process.exit(0);
}
const win = platform.startsWith("win");
const ext = win ? ".exe" : "";
const names = ["ffmpeg", "ffprobe"];
const dest = (n) => join(outDir, `${n}-${triple}${ext}`);
const license = join(outDir, "ffmpeg-LICENSE.txt");
if ([...names.map(dest), license].every((f) => existsSync(f))) process.exit(0);

const archive = `ffmpeg-${VERSION}-${platform}-lgpl.${win ? "zip" : "tar.xz"}`;
const get = async (url) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  return Buffer.from(await r.arrayBuffer());
};

const work = mkdtempSync(join(tmpdir(), "rarvs-ffmpeg-"));
try {
  console.log(`取得: ${BASE}/${archive}`);
  const data = await get(`${BASE}/${archive}`);
  const actual = createHash("sha256").update(data).digest("hex");
  if (actual !== SHA256[platform]) {
    throw new Error(`${archive} のチェックサムが一致しません (期待 ${SHA256[platform]}, 実際 ${actual})`);
  }
  const file = join(work, archive);
  writeFileSync(file, data);
  // Windows 10 以降の tar (bsdtar) は zip も展開できる。Git に付く GNU tar は展開できないので、場所を指定する
  const tar = process.platform === "win32" ? join(process.env.SystemRoot || "C:\\Windows", "System32", "tar.exe") : "tar";
  execFileSync(tar, ["-xf", file, "-C", work], { stdio: "inherit" });
  const top = join(work, archive.replace(/\.(zip|tar\.xz)$/, ""));
  const dir = join(top, "bin");
  mkdirSync(outDir, { recursive: true });
  for (const n of names) {
    const src = join(dir, `${n}${ext}`);
    if (!existsSync(src)) throw new Error(`${src} がありません`);
    copyFileSync(src, dest(n));
    console.log(`${n}: ${dest(n)}`);
  }
  copyFileSync(join(top, "LICENSE.txt"), license);
} finally {
  rmSync(work, { recursive: true, force: true });
}
