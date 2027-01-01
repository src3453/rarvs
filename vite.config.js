import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
// @ts-expect-error type error without @types/node package
import process from "node:process";
// @ts-expect-error type error without @types/node package
import { fileURLToPath } from "node:url";
const host = process.env.TAURI_DEV_HOST;
// Web 版を置く場所 (GitHub Pages では https://src3453.github.io/rarvs/app/)
const webBase = /** @type {"" | `/${string}`} */ (process.env.WEB_BASE ?? "/rarvs/app");
// Web 版では、Tauri の API を wasm のエンジンを呼ぶモジュールに差し替える
const webAlias = [{ find: /^@tauri-apps\/(api\/(core|event|webview|window)|plugin-(dialog|opener))$/, replacement: fileURLToPath(new URL("./src/web/tauri.ts", import.meta.url)) }];

// https://vite.dev/config/
// `--mode web` は、ブラウザだけで動く Web 版 (先に npm run wasm が要る)
export default defineConfig(({ mode }) => ({
  plugins: [
    // SvelteKit 3 では svelte.config.js の代わりにここで設定する。
    // Tauri には SSR 用の Node サーバーがないので、adapter-static の fallback で SPA にする。
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter({ fallback: "index.html", ...(mode === "web" && { pages: "build-web" }) }),
      ...(mode === "web" && { paths: { base: webBase } }),
    }),
  ],
  resolve: { alias: mode === "web" ? webAlias : [] },
  worker: { format: "es" },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      // ワークスペース構成なので Cargo の出力 (target/) と Rust クレートはリポジトリ直下にある。
      // ビルド中の .exe / .pdb はロックされていて監視すると EBUSY になるので除外する。
      ignored: ["**/src-tauri/**", "**/target/**", "**/crates/**"],
    },
  },
}));
