// 撮影所のブラウザ側。時計を止めておき、1 コマぶんずつ進めて部屋を動かす。
import { FPS, takes } from "./takes.js";
import { drawTelop, telops } from "./telop.js";

const q = new URLSearchParams(location.search);
const [mode, name, arg] = [q.get("mode"), q.get("name"), q.get("arg")];
const W = 1280, H = 960;
const log = (...a) => fetch("/log", { method: "POST", body: a.map((x) => (x instanceof Error ? x.stack : typeof x === "string" ? x : JSON.stringify(x))).join(" ") });
addEventListener("error", (e) => log("error:", e.message, e.filename, e.lineno));
addEventListener("unhandledrejection", (e) => log("rejection:", e.reason));
const warn = console.warn;
console.warn = (...a) => (log("warn:", ...a.map(String)), warn(...a));


/** 録ってある音を、頭から流す (audio.ts の Tape の代わり)。テレビとデッキのどちらか一方だけも流せる */
const PLAYER = `
class Tape extends AudioWorkletProcessor {
  constructor({ processorOptions: o }) {
    super();
    this.pcm = new Int16Array(o.pcm);
    this.tv = o.tv ? 1 : 0;
    this.room = o.room ? 1 : 0;
  }
  process(_, [tv, deck]) {
    const n = deck[0].length;
    for (let i = 0; i < n; i++) {
      const k = (currentFrame + i) * 3;
      tv[0][i] = this.tv * (this.pcm[k] ?? 0) / 32768;
      tv[1][i] = this.tv * (this.pcm[k + 1] ?? 0) / 32768;
      deck[0][i] = this.room * (this.pcm[k + 2] ?? 0) / 32768;
    }
    return true;
  }
}
registerProcessor("revhs-tape", Tape);
`;

const times = arg && mode !== "sound" ? arg.split(",").map(Number) : [];
const jpeg = async (canvas, to) => {
  const b = canvas.convertToBlob ? await canvas.convertToBlob({ type: "image/jpeg", quality: 0.92 }) : await new Promise((r) => canvas.toBlob(r, "image/jpeg", 0.92));
  await fetch(`/save?to=${encodeURIComponent(to)}`, { method: "POST", body: b });
};

if (mode === "telop") await telopPass();
else await roomPass().catch((e) => log(e));
await fetch("/done");

async function telopPass() {
  const list = telops[name];
  const c = new OffscreenCanvas(W, H);
  const g = c.getContext("2d", { willReadFrequently: true });
  if (times.length) {
    const v = document.createElement("canvas");
    [v.width, v.height] = [W, H];
    const vg = v.getContext("2d");
    for (const t of times) {
      drawTelop(g, list, t, W, H);
      vg.fillStyle = "#456";
      vg.fillRect(0, 0, W, H);
      vg.drawImage(c, 0, 0);
      await jpeg(v, `telop-${name}/${t.toFixed(2)}.jpg`);
    }
    return;
  }
  const n = Math.round(list.length * FPS);
  for (let i = 0; i < n; i++) {
    drawTelop(g, list, i / FPS, W, H);
    await fetch(`/frame?alpha=1&to=${encodeURIComponent(`telop-${name}.mkv`)}`, { method: "POST", body: g.getImageData(0, 0, W, H).data.buffer });
  }
}

async function roomPass() {
  const take = takes[name];
  const steps = await (await fetch(`/out/${name}/host.json`)).json();
  const sound = mode === "sound";
  const clock = { now: 0, t: -take.warm };

  // ---- 時計と乱数 ----
  performance.now = () => clock.now;
  const RealDate = Date;
  // 部屋の時計は、夜の 11 時 48 分から動かす
  const epoch = new RealDate(2026, 11, 24, 23, 48, 0).getTime();
  globalThis.Date = class extends RealDate {
    constructor(...a) {
      a.length ? super(...a) : super(epoch + clock.now);
    }
    static now() {
      return epoch + clock.now;
    }
  };
  let seed = 20261224;
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  // 部屋のほかに、three.js も毎コマ呼ばれるのを待つ
  let pending = [];
  globalThis.requestAnimationFrame = (f) => pending.push(f);
  localStorage.setItem("revhs-guide-hidden", "1");
  localStorage.setItem("revhs-language", "ja");
  // 画質は「高」(照り返し、被写界深度)。場面の切り替わりで絵が流れるので、モーションブラーだけ切る
  localStorage.setItem("revhs-quality", "high");
  localStorage.setItem("revhs-settings", JSON.stringify({ blur: false, adapt: false, scale: 1 }));

  // ---- 部屋のソースから呼ばれる入口 ----
  let room = null, drawing = false, shot = null, cut = true;
  const shotCanvas = new OffscreenCanvas(W, H).getContext("2d", { willReadFrequently: true });
  const last3 = [0, 0, 0];
  const worker = {
    onmessage: null,
    postMessage(m) {
      if (typeof m !== "string") return;
      const c = JSON.parse(m);
      if (["ack", "hold", "browse"].includes(c.t)) return;
      log(`  ${clock.t.toFixed(2)} 画面から: ${m}`);
    },
  };
  const stage = (globalThis.__stage = {
    worker,
    pcm: null,
    ready: (r) => (room = r),
    camera(camera) {
      const s = take.camera?.(clock.t);
      if (!s) return;
      shot = s;
      cut = Math.hypot(...s.at.map((v, i) => v - last3[i])) > 0.8;
      s.at.forEach((v, i) => (last3[i] = v));
      camera.fov = s.fov ?? 36;
      camera.updateProjectionMatrix();
      camera.position.set(...s.at);
      camera.up.set(Math.sin(s.roll ?? 0), Math.cos(s.roll ?? 0), 0);
      camera.lookAt(...s.look);
      camera.updateMatrixWorld();
    },
    /** 撮影のカメラに合わせて、ピントを合わせる範囲を決める。`deep` のない構図は、部屋の決め方のまま */
    focus(camera, [near, far, soft, dt]) {
      if (shot?.deep) {
        const at = Math.hypot(...shot.at.map((v, i) => v - shot.look[i]));
        [near, far, soft] = [Math.max(camera.near, at - shot.deep[0]), at + shot.deep[1], shot.soft ?? 0.011];
      }
      return [near, far, soft, cut ? 9 : dt];
    },
    render(draw) {
      if (!drawing) return;
      draw();
      // WebGPU の絵は、描いた直後でないと読めない
      shotCanvas.drawImage(canvas, 0, 0, W, H);
    },
    async worklet(ctx) {
      const url = URL.createObjectURL(new Blob([PLAYER], { type: "text/javascript" }));
      await ctx.audioWorklet.addModule(url);
    },
  });

  // ---- 音は、時計に合わせて進む AudioContext で録る ----
  let offline = null;
  if (sound) {
    const RATE = 48000;
    const total = Math.ceil((take.warm + take.length) * RATE);
    const pcm = new Int16Array(total * 3);
    let at = 0;
    for (const s of steps) {
      const [o, n] = s.a;
      const part = new Int16Array(await (await fetch(`/out/${name}/host.bin?at=${o + 4}&n=${n - 4}`)).arrayBuffer());
      if (at + part.length > pcm.length) break;
      pcm.set(part, at);
      at += part.length;
    }
    stage.pcm = { pcm: pcm.buffer, tv: arg === "tv", room: arg !== "tv" };
    offline = new OfflineAudioContext(2, total, RATE);
    Object.defineProperty(offline, "state", { get: () => "running" });
    offline.resumeReal = offline.resume.bind(offline);
    offline.resume = async () => {};
    globalThis.AudioContext = function () {
      return offline;
    };
  }

  const canvas = document.getElementById("room");
  Object.defineProperty(globalThis, "innerWidth", { value: W });
  Object.defineProperty(globalThis, "innerHeight", { value: H });
  Object.defineProperty(globalThis, "devicePixelRatio", { value: 1 });
  await import("/src/main.ts");
  for (let i = 0; i < 400 && !(room && pending.length); i++) await new Promise((r) => setTimeout(r, 25));
  if (!room) throw new Error("部屋が始まらない");
  const { touchOf } = await import("/src/touch.ts");
  const { models } = await import("/src/model.ts");
  const parts = { tv: models.tv, deck: models.deck, remote: models.remote, wall: models.wallbox };
  log(`描画: ${(await import("/src/quality.ts")).engine}`);
  let hovering = null;
  const api = Object.assign(Object.create(room), {
    models,
    touch: (model, part) => touchOf(parts[model].part(part)),
    down(model, part) {
      api.touch(model, part).press();
    },
    up(model, part) {
      api.touch(model, part).release();
    },
    card: (title) => [...room.cards.values()].find((c) => c.title === title),
    /** 棚に立っているテープ */
    /** そのテープを指す (棚から少し出てくる) */
    hover(title) {
      hovering = title;
      if (!title) canvas.dispatchEvent(new PointerEvent("pointerleave"));
    },
    /** 段ボール箱のラベルに書く */
    type(text) {
      const e = document.getElementById("address");
      e.value = text;
      e.setSelectionRange(text.length, text.length);
      e.dispatchEvent(new Event("input"));
    },
    spine: (title) => room.shelf.items.find((i) => i.tape?.card.title === title)?.object,
  });

  // ---- 1 コマずつ ----
  const warm = Math.round(take.warm * FPS), total = warm + Math.round(take.length * FPS);
  const cues = [...take.cues].map(([t, f]) => [Math.round((t + take.warm) * FPS), f]).sort((a, b) => a[0] - b[0]);
  const wanted = new Set(times.map((t) => warm + Math.round(t * FPS)));
  const last = mode === "still" ? Math.max(...wanted) : total - 1;
  worker.onmessage({ data: true });

  const step = async (i) => {
    clock.now = (i * 1000) / FPS;
    clock.t = i / FPS - take.warm;
    const s = steps[i];
    if (s) {
      // 映像は、描くコマでだけ読む
      const near = mode === "video" ? i >= warm - 90 : mode === "still" ? [...wanted].some((w) => i <= w && i > w - 40) : false;
      if (s.v && near) worker.onmessage({ data: await (await fetch(`/out/${name}/host.bin?at=${s.v[0]}&n=${s.v[1]}`)).arrayBuffer() });
      const [o, n] = s.a;
      worker.onmessage({ data: await (await fetch(`/out/${name}/host.bin?at=${o}&n=${n}`)).arrayBuffer() });
      for (const t of s.text) worker.onmessage({ data: t });
    }
    while (cues.length && cues[0][0] <= i) cues.shift()[1](api);
    take.each?.(clock.t, api);
    if (hovering) {
      const p = api.spine(hovering).position.clone();
      api.spine(hovering).parent.localToWorld(p);
      p.z += 0.5;
      p.project(room.camera);
      canvas.dispatchEvent(new PointerEvent("pointermove", { clientX: ((p.x + 1) / 2) * W, clientY: ((1 - p.y) / 2) * H, pointerType: "mouse" }));
    }
    // 字体と写真の読み込みを待つ
    if (i < warm || s?.text.length) await new Promise((r) => setTimeout(r, i < 90 ? 12 : 0));
    drawing = mode === "video" ? i >= warm : mode === "still" && wanted.has(i);
    const due = pending;
    pending = [];
    for (const f of due) f(clock.now);
  };

  if (!sound) room.audio.start = async () => {};
  if (sound) {
    // 部屋の音の用意 (灯りのひもを引いたとき) は、非同期に終わる。始まる前に済ませておく
    await room.audio.start();
    for (let i = 0; i < 100 && !(room.audio.crtOn && room.audio.room?.buffer); i++) await new Promise((r) => setTimeout(r, 20));
    let i = 0;
    const next = async () => {
      await step(i++);
      if (i < total) schedule();
      await offline.resumeReal();
    };
    const schedule = () => {
      const at = (Math.ceil(((i / FPS) * 48000) / 128) * 128) / 48000;
      if (at < offline.length / 48000) offline.suspend(at).then(next);
    };
    schedule();
    const out = await offline.startRendering();
    await fetch(`/save?to=${encodeURIComponent(`${name}/${arg === "tv" ? "tv" : "room"}.f32`)}`, { method: "POST", body: interleave(out, warm) });
    return;
  }

  const began = RealDate.now();
  for (let i = 0; i <= last; i++) {
    await step(i);
    if (!drawing) continue;
    if (mode === "still") {
      await jpeg(shotCanvas.canvas, `${name}/still-${clock.t.toFixed(2)}.jpg`);
      continue;
    }
    const px = shotCanvas.getImageData(0, 0, W, H).data;
    await fetch(`/frame?to=${encodeURIComponent(`${name}/room.mkv`)}`, { method: "POST", body: px.buffer });
    if (i % 300 === 0) log(`  ${clock.t.toFixed(1)} 秒 / ${take.length}  (${((i - warm) / ((RealDate.now() - began) / 1000)).toFixed(1)} コマ/秒)`);
  }
}

function interleave(b, warm) {
  const skip = Math.round((warm / FPS) * 48000);
  const [l, r] = [b.getChannelData(0), b.getChannelData(1)];
  const out = new Float32Array((l.length - skip) * 2);
  for (let i = skip; i < l.length; i++) {
    out[(i - skip) * 2] = l[i];
    out[(i - skip) * 2 + 1] = r[i];
  }
  return out.buffer;
}
