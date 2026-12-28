// フォントエディタを開く: node serve.mjs [--port 7395]
// 原本 (../rarvs_osd.txt) から TTF だけを作り直す: node serve.mjs --build
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import { fileURLToPath } from "node:url";
import { format, parse, ttf } from "./font.js";

const here = (name) => fileURLToPath(new URL(name, import.meta.url));
const SOURCE = here("../rarvs_osd.txt"), TTF = here("../rarvs_osd.ttf");
const FILES = { "/": ["index.html", "text/html"], "/editor.js": ["editor.js", "text/javascript"], "/font.js": ["font.js", "text/javascript"], "/jiskan.js": ["jiskan.js", "text/javascript"], "/preview.js": ["preview.js", "text/javascript"], "/jiskan16.bin": ["../../../rarvs-jtes/fonts/jiskan16.bin", "application/octet-stream"] };

const read = () => fs.readFileSync(SOURCE, "utf8").replace(/\r\n/g, "\n");
const tag = (text) => `"${createHash("sha256").update(text).digest("hex").slice(0, 16)}"`;

/** 途中で止まっても壊れたファイルを残さないように、書き終えてから置き換える */
function put(path, data) {
  fs.writeFileSync(path + ".tmp", data);
  fs.renameSync(path + ".tmp", path);
}

/** 原本と TTF を書く。読めない原本なら、何も書かずに例外を投げる */
function save(text) {
  const font = parse(text), clean = format(font), bytes = ttf(font);
  put(SOURCE, clean);
  put(TTF, bytes);
  return clean;
}

if (process.argv.includes("--build")) {
  save(read());
  console.log("rarvs_osd.ttf を作りました");
} else {
  const at = process.argv.indexOf("--port"), port = at < 0 ? 7395 : +process.argv[at + 1];
  const hosts = [`localhost:${port}`, `127.0.0.1:${port}`];
  http.createServer(async (req, res) => {
    const send = (status, type, body, more = {}) => res.writeHead(status, { "Content-Type": `${type}; charset=utf-8`, "Cache-Control": "no-store", ...more }).end(body);
    // ほかのページからは読み書きさせない
    const { host, origin } = req.headers;
    if (!hosts.includes(host) || (origin && origin !== `http://${host}`)) return send(403, "text/plain", "");
    try {
      if (req.url === "/font" && req.method === "GET") {
        const text = read();
        return send(200, "text/plain", text, { ETag: tag(text) });
      }
      if (req.url === "/font" && req.method === "PUT") {
        const parts = [];
        for await (const part of req) parts.push(part);
        if (req.headers["if-match"] !== tag(read())) return send(409, "text/plain", "ほかで原本が書き換えられています");
        return send(200, "text/plain", "", { ETag: tag(save(Buffer.concat(parts).toString("utf8"))) });
      }
      const file = req.method === "GET" && FILES[req.url];
      if (file) return send(200, file[1], fs.readFileSync(here(file[0])));
      send(404, "text/plain", "");
    } catch (e) {
      send(400, "text/plain", e.message);
    }
  }).listen(port, "127.0.0.1", () => console.log(`http://localhost:${port} を開いてください`));
}
