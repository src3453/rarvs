// 撮影所: reVHS の画面側 (revhs/web) を書き換えずに、時計・通信・描画だけを差し替えて 1 コマずつ動かす。
//
// node studio.mjs host  <take>            デッキ本体を動かし、映像・音・状態を out/<take>/host.bin に録る
// node studio.mjs still <take> <秒,秒,…>  構図の確認用に、その時刻だけを JPEG で書き出す
// node studio.mjs video <take>            全コマを out/<take>/room.mkv に書き出す
// node studio.mjs sound <take>            部屋の音を out/<take>/{tv,room}.wav に書き出す
// node studio.mjs telop <名前> [秒,秒,…]  テロップを out/telop-<名前>.mkv (か JPEG) に書き出す
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { FEED, FPS, REELS, SHELF, takes } from "./takes.js";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB = path.join(HERE, "../web");
const REPO = path.join(HERE, "../..");
const OUT = path.join(HERE, "out");
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const slash = (p) => p.replaceAll("\\", "/");
export const W = 1280, H = 960;

const [mode, name, arg] = process.argv.slice(2);
const dir = path.join(OUT, name ?? "");
fs.mkdirSync(dir, { recursive: true });

// ---- デッキ本体を録る ----

/** 小道具の棚: 題だけの空のファイルを並べる (中身は読まれない) */
function props() {
  const shelf = path.join(OUT, "props", SHELF.name);
  fs.mkdirSync(shelf, { recursive: true });
  for (const f of SHELF.folders) fs.mkdirSync(path.join(shelf, f), { recursive: true });
  for (const [title, year] of SHELF.tapes) {
    const file = path.join(shelf, `${title}.mp4`);
    if (!fs.existsSync(file)) fs.writeFileSync(file, "");
    const when = new Date(year, 6, 1);
    fs.utimesSync(file, when, when);
  }
  for (const [title, source, year] of REELS) {
    const file = path.join(shelf, `${title}.mp4`);
    const from = path.join(OUT, source);
    if (!fs.existsSync(from) || (fs.existsSync(file) && fs.statSync(file).size === fs.statSync(from).size)) continue;
    fs.copyFileSync(from, file);
    const when = new Date(year, 6, 1);
    fs.utimesSync(file, when, when);
  }
  return shelf;
}

async function record(take) {
  const shelf = props();
  const home = path.join(dir, "home");
  fs.rmSync(home, { recursive: true, force: true });
  fs.mkdirSync(home, { recursive: true });
  // 壁の箱につなぐ、外部の映像
  const feed = take.feed && spawn(path.join(REPO, "target/teaser/release/revhs-teaser2.exe"), ["spout", take.feed, FEED], { stdio: "ignore" });
  const port = 7431 + Object.keys(takes).indexOf(name);
  const child = spawn(path.join(REPO, "target/teaser/release/revhs.exe"), ["--serve", "--port", String(port)], { env: { ...process.env, REVHS_HOME: home }, stdio: "ignore" });
  child.on("exit", (c) => c && console.log("デッキ本体が終わった", c));
  for (let i = 0; i < 80; i++) {
    if (await fetch(`http://127.0.0.1:${port}/`).then((r) => r.ok, () => false)) break;
    await new Promise((r) => setTimeout(r, 100));
  }
  const ws = new WebSocket(`ws://127.0.0.1:${port}/ws?lang=ja`, { headers: { origin: `http://127.0.0.1:${port}` } });
  ws.binaryType = "arraybuffer";
  await new Promise((ok, no) => ((ws.onopen = ok), (ws.onerror = no)));
  const bin = fs.createWriteStream(path.join(dir, "host.bin"));
  const steps = [];
  let at = 0, now = { text: [] };
  const tapes = new Map();
  const total = Math.round((take.warm + take.length) * FPS);
  const queue = [...take.host].map(([t, m]) => [Math.round((t + take.warm) * FPS), m]).sort((a, b) => a[0] - b[0]);
  const send = (m) => {
    const c = JSON.parse(JSON.stringify(m).replace("$SHELF", slash(shelf).replaceAll("/", "\\\\")));
    if (c.id?.startsWith("$")) c.id = tapes.get(c.id.slice(1));
    if (c.t === "insert" && !c.id) throw new Error("テープが棚にない");
    ws.send(JSON.stringify(c));
  };
  let worst = null;
  await new Promise((done) => {
    ws.onmessage = ({ data }) => {
      if (typeof data === "string") {
        const m = JSON.parse(data);
        if (m.t === "shelf") for (const c of m.shelf.tapes) tapes.set(c.title || c.note, c.id);
        if (m.t === "stats") worst = m;
        if (m.t === "message") console.log("知らせ:", m.text);
        now.text.push(data);
        return;
      }
      const b = Buffer.from(data);
      const slot = [at, b.length];
      at += b.length;
      bin.write(b);
      if (b[0] === 2) {
        // 音は毎フィールド届くので、これを区切りにする
        now = { a: slot, text: now.closed ? [] : now.text };
        steps.push(now);
        now.closed = true;
        const k = steps.length;
        while (queue.length && queue[0][0] <= k) send(queue.shift()[1]);
        if (k >= total + 4) done();
      } else {
        now.v = slot;
        ws.send('{"t":"ack"}');
      }
    };
  });
  ws.close();
  child.kill();
  feed?.kill();
  await new Promise((r) => bin.end(r));
  fs.writeFileSync(path.join(dir, "host.json"), JSON.stringify(steps.map(({ a, v, text }) => ({ a, v, text }))));
  const modes = [];
  steps.forEach((s, i) => s.text.forEach((t) => {
    const m = JSON.parse(t);
    if (m.t === "state" && m.deck.mode !== modes.at(-1)?.[1]) modes.push([(i / FPS - take.warm).toFixed(2), m.deck.mode]);
  }));
  console.log(`${steps.length} フィールド、映像なし ${steps.filter((s) => !s.v).length}`, "仕切り直し", worst?.resets, "\n", modes.map((m) => m.join(" ")).join(" | "));
}

// ---- 画面を動かす ----

const require = createRequire(path.join(WEB, "package.json"));
const vite = await import(pathToFileURL(require.resolve("vite")).href);

/** 部屋のソースはそのまま読み、時計・通信・描画の入口だけを差し替える */
const patch = {
  name: "teaser",
  enforce: "pre",
  transform(code, id) {
    code = code.replaceAll("\r\n", "\n");
    const swap = (from, to) => {
      if (!code.includes(from)) throw new Error(`${id}: 差し替える場所がない: ${from}`);
      code = code.replace(from, () => to);
    };
    if (id.endsWith("/web/src/link.ts")) {
      swap("this.worker = new Worker(code);", "this.worker = globalThis.__stage.worker;");
      return code;
    }
    if (id.endsWith("/web/src/main.ts")) {
      swap("  moveCamera(dt);\n  moveHand(dt);", "  moveCamera(dt);\n  globalThis.__stage.camera(camera);\n  moveHand(dt);");
      swap("composer.lens.focus(Math.max(camera.near, near), far, close ? SOFT.close : SOFT.room, dt);", "composer.lens.focus(...globalThis.__stage.focus(camera, [Math.max(camera.near, near), far, close ? SOFT.close : SOFT.room, dt]));");
      swap("  composer.render(dt);", "  globalThis.__stage.render(() => composer.render(dt), renderer);");
      return `${code}
globalThis.__stage.ready({ scene, camera, room, tv, deck, shelf, remote, cables, wall, clock, parcel, hand, spin, audio, cards, link,
  go, pick, insert, shelve, takeOut, pullCord, openLid, toggleRemote, swapCable, moveWire, writeAddress, stopAddress, lidPressed,
  look() { grip = "look"; spin.set(0, 0); audio.rattle(hand.group.position); }, relax() { grip = "hold"; },
  get grip() { return grip; }, get where() { return where; } });
`;
    }
    if (id.endsWith("/web/src/audio.ts")) {
      swap("await ctx.audioWorklet.addModule(url);", "await globalThis.__stage.worklet(ctx, url);");
      swap('{ numberOfInputs: 0, numberOfOutputs: 2, outputChannelCount: [2, 1] }', "{ numberOfInputs: 0, numberOfOutputs: 2, outputChannelCount: [2, 1], processorOptions: globalThis.__stage.pcm }");
      return code;
    }
  },
};

async function studio() {
  const server = await vite.createServer({
    root: WEB,
    configFile: false,
    logLevel: "warn",
    appType: "custom",
    cacheDir: path.join(OUT, ".vite"),
    plugins: [patch],
    server: { middlewareMode: true, hmr: false, ws: false, watch: null, fs: { allow: [WEB, HERE, path.join(REPO, "crates/rarvs-osd/fonts")] } },
  });
  const files = new Map();
  let encoder = null, finish;
  const finished = new Promise((r) => (finish = r));
  const body = async (req) => {
    const parts = [];
    for await (const p of req) parts.push(p);
    return Buffer.concat(parts);
  };
  const app = http.createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    try {
      if (url.pathname === "/stage") {
        res.setHeader("content-type", "text/html; charset=utf-8");
        return res.end(fs.readFileSync(path.join(HERE, "stage.html"), "utf8").replace("__TEASER__", slash(HERE)));
      }
      if (url.pathname.startsWith("/out/")) {
        const file = path.join(OUT, decodeURIComponent(url.pathname.slice(5)));
        const from = +(url.searchParams.get("at") ?? 0), n = url.searchParams.get("n");
        if (!files.has(file)) files.set(file, fs.openSync(file, "r"));
        const size = n ? +n : fs.fstatSync(files.get(file)).size;
        const b = Buffer.allocUnsafe(size);
        fs.readSync(files.get(file), b, 0, size, from);
        return res.end(b);
      }
      if (url.pathname.startsWith("/photo/")) {
        res.statusCode = 404;
        return res.end();
      }
      if (url.pathname === "/frame") {
        const b = await body(req);
        if (!encoder) {
          const to = url.searchParams.get("to"), alpha = url.searchParams.get("alpha");
          encoder = spawn("ffmpeg", ["-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", `${W}x${H}`, "-r", "60000/1001", "-i", "-",
            ...(alpha ? ["-c:v", "ffv1", "-pix_fmt", "bgra"] : ["-c:v", "libx264", "-preset", "veryfast", "-crf", "8", "-pix_fmt", "yuv444p", "-colorspace", "bt709", "-color_range", "tv"]),
            path.join(OUT, to)], { stdio: ["pipe", "inherit", "inherit"] });
          encoder.done = new Promise((r) => encoder.on("close", r));
        }
        if (!encoder.stdin.write(b)) await new Promise((r) => encoder.stdin.once("drain", r));
        return res.end();
      }
      if (url.pathname === "/save") {
        fs.writeFileSync(path.join(OUT, url.searchParams.get("to")), await body(req));
        return res.end();
      }
      if (url.pathname === "/log") {
        console.log((await body(req)).toString());
        return res.end();
      }
      if (url.pathname === "/done") {
        if (encoder) {
          encoder.stdin.end();
          await encoder.done;
        }
        res.end();
        return finish();
      }
    } catch (e) {
      console.error(req.url, e);
      res.statusCode = 500;
      return res.end(String(e));
    }
    server.middlewares(req, res);
  });
  await new Promise((r) => app.listen(0, "127.0.0.1", r));
  const port = app.address().port;
  const query = new URLSearchParams({ mode, name: name ?? "", arg: arg ?? "" });
  const profile = path.join(OUT, `.chrome-${process.pid}`);
  const chrome = spawn(CHROME, [
    "--headless=new", `--user-data-dir=${profile}`, `--window-size=${W},${H}`, "--force-device-scale-factor=1", "--hide-scrollbars", "--mute-audio", "--no-first-run", "--lang=ja",
    "--enable-unsafe-webgpu", "--use-angle=d3d11", "--ignore-gpu-blocklist", "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--autoplay-policy=no-user-gesture-required",
    `http://127.0.0.1:${port}/stage?${query}`,
  ], { stdio: "ignore" });
  await finished;
  chrome.kill();
  app.closeAllConnections();
  app.close();
  await server.close();
  await new Promise((r) => setTimeout(r, 600));
  try {
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 8, retryDelay: 400 });
  } catch {
    // ブラウザがまだつかんでいる。次に片付ける
  }
}

if (mode === "host") await record(takes[name]);
else await studio();
process.exit(0);
