// wasm のエンジンを動かすワーカー。1 フィールドずつ進め、その合間に画面からのコマンドを受ける。
import init, { WebEngine } from "./pkg/rarvs_web.js";
import type { Reply, Request } from "./protocol.ts";

const post = (reply: Reply, transfer: Transferable[] = []) => self.postMessage(reply, { transfer });

const BYTES = new Set(["get_scope_lines", "get_sync_view"]);

let engine: WebEngine | undefined;
let visible = true;
const waiting: Request[] = [];

function die(error: unknown) {
  engine = undefined;
  waiting.length = 0;
  post({ type: "dead", error: error instanceof Error ? error.message : String(error) });
}

/** エンジンを呼ぶ。コマンドのエラーは文字列で来るが、それ以外の例外の後はエンジンの状態が壊れている */
function guard(f: (engine: WebEngine) => void) {
  if (!engine) return;
  try {
    f(engine);
  } catch (e) {
    die(e);
  }
}

// ---- コマンド ----
function call(engine: WebEngine, { id, cmd, args }: Request & { type: "invoke" }) {
  try {
    if (BYTES.has(cmd)) {
      const value = engine.invoke_bytes(cmd, args).buffer as ArrayBuffer;
      post({ type: "result", id, value }, [value]);
    } else {
      post({ type: "result", id, value: JSON.parse(engine.invoke(cmd, args)) });
    }
  } catch (e) {
    post({ type: "result", id, error: e instanceof Error ? e.message : String(e) });
    if (typeof e !== "string") throw e;
  }
}

// ---- カメラと動画 ----
let canvas: OffscreenCanvasRenderingContext2D | null = null;
function push(engine: WebEngine, bitmap: ImageBitmap) {
  const [w, h] = engine.picture_size(bitmap.width, bitmap.height);
  canvas ??= new OffscreenCanvas(w, h).getContext("2d", { willReadFrequently: true });
  if (!canvas) return;
  if (canvas.canvas.width !== w || canvas.canvas.height !== h) [canvas.canvas.width, canvas.canvas.height] = [w, h];
  canvas.imageSmoothingQuality = "high";
  canvas.drawImage(bitmap, 0, 0, w, h);
  bitmap.close();
  const { data } = canvas.getImageData(0, 0, w, h);
  engine.push_picture(new Uint8Array(data.buffer), w, h);
}

function handle(m: Request) {
  guard((engine) => {
    if (m.type === "invoke") call(engine, m);
    else if (m.type === "source") m.kind === "camera" ? engine.open_camera(m.name) : engine.open_video(m.name);
    else if (m.type === "camera-ended") engine.camera_ended();
    else if (m.type === "picture") {
      if (m.clock) engine.set_playback(m.clock.mode, m.clock.position, m.clock.duration);
      push(engine, m.bitmap);
      post({ type: "picture-done" });
    }
  });
}

self.onmessage = ({ data }: MessageEvent<Request>) => {
  if (data.type === "visible") {
    visible = data.visible;
    wake();
  } else if (engine) handle(data);
  else waiting.push(data);
};

// ---- 1 フィールドずつ進める ----
let running = false;
/** 次のフィールドを始める時刻 [ms] */
let due = 0;
// setTimeout(0) は 4 ms まで延びるので、間に合っていないときはメッセージで順番を譲る
const turn = new MessageChannel();
turn.port1.onmessage = tick;

function wake() {
  if (running || !engine || !visible) return;
  running = true;
  turn.port2.postMessage(null);
}

function tick() {
  running = false;
  guard((engine) => {
    const now = performance.now();
    due = Math.max(due, now - 50) + engine.period_ms();
    if (engine.step()) {
      const frame = engine.frame().buffer as ArrayBuffer;
      post({ type: "frame", frame }, [frame]);
    }
  });
  if (!engine || !visible) return;
  running = true;
  const rest = due - performance.now();
  if (rest > 1) setTimeout(tick, rest);
  else turn.port2.postMessage(null);
}

init()
  .then(() => {
    engine = new WebEngine();
    for (const m of waiting.splice(0)) handle(m);
    wake();
  })
  .catch(die);
