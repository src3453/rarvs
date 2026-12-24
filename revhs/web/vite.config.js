import { defineConfig } from "vite";

// 開発中は Vite (1430) で開き、通信だけをデッキ本体 (7390) に渡す
const deck = `http://127.0.0.1:${process.env.REVHS_PORT ?? 7390}`;

export default defineConfig({
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 1430,
    strictPort: true,
    // 画面の文字の書体は、RARVS のものを使う
    fs: { allow: [".", "../../crates/rarvs-composite/fonts"] },
    proxy: { "/ws": { target: deck, ws: true }, "/photo": { target: deck } },
  },
  build: { chunkSizeWarningLimit: 1200 },
});
