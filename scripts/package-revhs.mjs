// reVHS の Windows 用の配布物 `target/release/reVHS_windows_x64.zip` を作る。先に実行ファイルをビルドしておく。
// 入れるもの: revhs.exe、LGPL 版の ffmpeg / ffprobe、WebView2 ランタイムの導入プログラム、ライセンスの表記。
// VC++ のランタイムは実行ファイルに静的リンクしてあるので、入れない (revhs/host/build.rs)。
import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") throw new Error("Windows でだけ動きます");

const TRIPLE = "x86_64-pc-windows-msvc";
const NAME = "reVHS";
// Microsoft が案内している、いつも最新の導入プログラムを返す URL。中身が変わるので、ハッシュではなく署名で確かめる
const WEBVIEW2 = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const release = join(root, "target", "release");
const binaries = join(root, "src-tauri", "binaries");
const work = join(root, "target", "revhs-package");
const out = join(work, NAME);
const system = join(process.env.SystemRoot || "C:\\Windows", "System32");

const exe = join(release, "revhs.exe");
if (!existsSync(exe)) throw new Error(`${exe} がありません。先に cargo build --release -p revhs を実行してください`);

execFileSync(process.execPath, [join(root, "scripts", "prepare-ffmpeg.mjs")], {
  stdio: "inherit",
  env: { ...process.env, TAURI_ENV_TARGET_TRIPLE: TRIPLE },
});

rmSync(work, { recursive: true, force: true });
mkdirSync(join(out, "licenses"), { recursive: true });
copyFileSync(exe, join(out, "revhs.exe"));
for (const n of ["ffmpeg", "ffprobe"]) copyFileSync(join(binaries, `${n}-${TRIPLE}.exe`), join(out, `${n}.exe`));
copyFileSync(join(binaries, "ffmpeg-LICENSE.txt"), join(out, "licenses", "ffmpeg-LICENSE.txt"));

const setup = join(out, "MicrosoftEdgeWebview2Setup.exe");
const r = await fetch(WEBVIEW2);
if (!r.ok) throw new Error(`${WEBVIEW2}: ${r.status}`);
writeFileSync(setup, Buffer.from(await r.arrayBuffer()));
const signer = execFileSync(
  join(system, "WindowsPowerShell", "v1.0", "powershell.exe"),
  [
    "-NoProfile",
    "-Command",
    "$s = Get-AuthenticodeSignature -LiteralPath $env:SETUP; if ($s.Status -eq 'Valid') { $s.SignerCertificate.Subject }",
  ],
  // PowerShell 7 から動かすと、7 用のモジュールを読もうとして失敗するので、既定の場所に戻す
  { encoding: "utf8", env: { ...process.env, SETUP: setup, PSModulePath: "" } },
).trim();
if (!/(^|, )O=Microsoft Corporation(,|$)/.test(signer)) throw new Error(`WebView2 の導入プログラムの署名を確認できません: ${signer}`);

// 表記の中のリンク (音楽の作者など) が切れないように、リンク先のファイルも同じ並びで入れる
const notices = "THIRD_PARTY_NOTICES.md";
const linked = [...readFileSync(join(root, notices), "utf8").matchAll(/\]\(([^)#:]+)\)/g)].map((m) => m[1]);
for (const f of new Set(["LICENSE", notices, ...linked])) cpSync(join(root, f), join(out, "licenses", f));

const zip = join(release, `${NAME}_windows_x64.zip`);
rmSync(zip, { force: true });
// Windows 10 以降の tar (bsdtar) は、拡張子から zip と分かる
execFileSync(join(system, "tar.exe"), ["-a", "-cf", zip, "-C", work, NAME], { stdio: "inherit" });
rmSync(work, { recursive: true, force: true });
console.log(zip);
