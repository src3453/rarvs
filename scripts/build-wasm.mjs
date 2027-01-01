// Web 版のエンジン (crates/rarvs-web) を wasm にビルドし、src/web/pkg に置く。
//   rustup target add wasm32-unknown-unknown
//   cargo install wasm-bindgen-cli --version <Cargo.lock の wasm-bindgen と同じ版>
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: "inherit" });

const version = /name = "wasm-bindgen"\r?\nversion = "([^"]+)"/.exec(readFileSync(join(root, "Cargo.lock"), "utf8"))[1];
// 版を合わせた CLI をリポジトリの中にも置ける: cargo install ... --root target/tools
const local = join(root, "target/tools/bin", process.platform === "win32" ? "wasm-bindgen.exe" : "wasm-bindgen");
const bindgen = existsSync(local) ? local : "wasm-bindgen";
let found = "";
try {
  found = execFileSync(bindgen, ["--version"], { encoding: "utf8" }).trim().split(" ")[1];
} catch {}
if (found !== version) {
  console.error(
    `wasm-bindgen ${version} が要ります (${found ? `見つかったのは ${found}` : "見つかりません"})。\n` +
      `  cargo install wasm-bindgen-cli --version ${version} --locked --root target/tools`,
  );
  process.exit(1);
}

run("cargo", ["build", "--locked", "--profile", "web", "--target", "wasm32-unknown-unknown", "-p", "rarvs-web"]);
const target = resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
const out = join(root, "src/web/pkg");
run(bindgen, [
  "--target", "web", "--remove-name-section", "--remove-producers-section", "--out-dir", out,
  join(target, "wasm32-unknown-unknown/web/rarvs_web.wasm"),
]);
console.log(`src/web/pkg/rarvs_web_bg.wasm: ${(statSync(join(out, "rarvs_web_bg.wasm")).size / 1e6).toFixed(1)} MB`);
