// Settings drawer of the camera app. It reuses the desktop parameter
// definitions (src/lib/params.ts) and is bundled into a single script, because
// a WebView cannot load ES modules from file:///android_asset.
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";
import { copyFileSync } from "node:fs";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const outDir = here("../android/app/build/drawerAssets/drawer");

export default defineConfig({
  root: here("."),
  publicDir: false,
  plugins: [
    svelte({ configFile: false, compilerOptions: { css: "injected" } }),
    { name: "copy-html", closeBundle: () => copyFileSync(here("index.html"), `${outDir}/index.html`) },
  ],
  define: { "process.env.NODE_ENV": '"production"' },
  build: {
    outDir,
    emptyOutDir: true,
    lib: { entry: here("main.ts"), formats: ["iife"], name: "drawer", fileName: () => "drawer.js" },
  },
});
