// ビルド時に LGPL 版の ffmpeg / ffprobe を src-tauri/binaries へ用意する (Tauri の externalBin 用)。
// BtbN/FFmpeg-Builds の `*-lgpl` ビルド (libx264 などの GPL ライブラリを含まない) を取得し、
// 同じリリースの checksums.sha256 で検証してから `<名前>-<ターゲットtriple>[.exe]` として置く。
// 対応は Windows / Linux (x64, arm64)。macOS には LGPL の配布元が無いので同梱しない (PATH 上の ffmpeg を使う)。
import { execFileSync, execSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "src-tauri", "binaries");
const BASE = process.env.FFMPEG_BUILDS_URL || "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest";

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
if (names.every((n) => existsSync(dest(n)))) process.exit(0);

const archive = `ffmpeg-master-latest-${platform}-lgpl.${win ? "zip" : "tar.xz"}`;
const get = async (url) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  return Buffer.from(await r.arrayBuffer());
};

const work = mkdtempSync(join(tmpdir(), "rarvs-ffmpeg-"));
try {
  console.log(`取得: ${BASE}/${archive}`);
  const data = await get(`${BASE}/${archive}`);
  const sums = (await get(`${BASE}/checksums.sha256`)).toString("utf8");
  const expected = sums
    .split(/\r?\n/)
    .map((l) => l.trim().split(/\s+\*?/))
    .find(([, f]) => f === archive)?.[0];
  const actual = createHash("sha256").update(data).digest("hex");
  if (!expected || expected.toLowerCase() !== actual) {
    throw new Error(`${archive} のチェックサムが一致しません (期待 ${expected}, 実際 ${actual})`);
  }
  const file = join(work, archive);
  writeFileSync(file, data);
  // Windows 10 以降の tar (bsdtar) は zip も展開できる
  execFileSync("tar", ["-xf", file, "-C", work], { stdio: "inherit" });
  const dir = join(work, archive.replace(/\.(zip|tar\.xz)$/, ""), "bin");
  mkdirSync(outDir, { recursive: true });
  for (const n of names) {
    const src = join(dir, `${n}${ext}`);
    if (!existsSync(src)) throw new Error(`${src} がありません`);
    copyFileSync(src, dest(n));
    console.log(`${n}: ${dest(n)}`);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
