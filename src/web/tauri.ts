// Web 版で @tauri-apps/* の代わりに読み込むモジュール (vite.config.js の別名)。
// 画面のコードはそのまま使い、コマンドを wasm のエンジンを動かすワーカーへ渡す。
import { t } from "#lib/i18n.svelte.ts";
import { cameraNames, closeCamera, openCamera } from "./camera.ts";
import { pictureDone } from "./feed.ts";
import { download, fileAt, onDrop, pickFile, pickTarget, targetAt } from "./files.ts";
import type { ExportReply, ExportRequest, Reply, Request } from "./protocol.ts";
import { closeVideo, openVideo, playback, seek, setMode, videoPath } from "./video.ts";

const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
const send = (request: Request, transfer: Transferable[] = []) => worker.postMessage(request, transfer);

const pending = new Map<number, { resolve: (value: any) => void; reject: (error: string) => void }>();
let nextId = 0;
/** エンジンが止まった理由 */
let dead: string | null = null;
let lastStats: object | null = null;
let frame = new ArrayBuffer(0);

worker.onmessage = ({ data }: MessageEvent<Reply>) => {
  if (data.type === "result") {
    const waiter = pending.get(data.id);
    pending.delete(data.id);
    if (data.error === undefined) waiter?.resolve(data.value);
    else waiter?.reject(data.error);
  } else if (data.type === "frame") frame = data.frame;
  else if (data.type === "picture-done") pictureDone();
  else die(data.error);
};
worker.onerror = (e) => die(e.message || t("web.engine.load", "エンジンを読み込めません"));

function die(error: string) {
  console.error(error);
  dead = t("web.engine.dead", "エンジンが止まりました。ページを再読み込みしてください ({error})", { error });
  closeCamera();
  closeVideo();
  for (const { reject } of pending.values()) reject(dead);
  pending.clear();
}

const visibility = () => send({ type: "visible", visible: document.visibilityState === "visible" });
document.addEventListener("visibilitychange", visibility);
visibility();

function command(cmd: string, args: object): Promise<any> {
  if (dead) return Promise.reject(dead);
  return new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    send({ type: "invoke", id, cmd, args: JSON.stringify(args) });
  });
}

async function openSource(args: { req?: { kind?: string; device?: string; path?: string } }) {
  const { kind, device = "", path = "" } = args.req ?? {};
  if (kind !== "camera" && kind !== "file") {
    await command("open_source", args);
    closeCamera();
    closeVideo();
    return null;
  }
  if (dead) throw dead;
  if (kind === "file") {
    const file = fileAt(path);
    if (!file) throw t("web.video.missing", "ファイルを選び直してください");
    const start = await openVideo(path, file, (bitmap, clock) => send({ type: "picture", bitmap, clock }, [bitmap]));
    closeCamera();
    send({ type: "source", kind: "video", name: file.name });
    start();
    return null;
  }
  const name = await openCamera(device, {
    picture: (bitmap) => send({ type: "picture", bitmap }, [bitmap]),
    ended: () => send({ type: "camera-ended" }),
  });
  if (name !== null) {
    closeVideo();
    send({ type: "source", kind: "camera", name });
  }
  return name;
}

// ---- 書き出し ----
type Progress = { done: number; total: number | null; finished: boolean; error: string | null };
const progressHandlers = new Set<(e: { payload: Progress }) => void>();
let exporter: Worker | null = null;
/** ページを閉じると書き出しが消えるので、確かめる */
const confirmLeave = (e: BeforeUnloadEvent) => e.preventDefault();

async function startExport({ input, output }: { input: string; output: string }) {
  if (exporter) throw "書き出し中です";
  const file = fileAt(input);
  if (!file) throw t("web.video.missing", "ファイルを選び直してください");
  const mine = (exporter = new Worker(new URL("./export.worker.ts", import.meta.url), { type: "module" }));
  const report = (p: Partial<Progress>) => {
    for (const f of progressHandlers) f({ payload: { done: 0, total: null, finished: false, error: null, ...p } });
  };
  const finish = (error: string | null) => {
    mine.terminate();
    exporter = null;
    window.removeEventListener("beforeunload", confirmLeave);
    report({ finished: true, error });
  };
  window.addEventListener("beforeunload", confirmLeave);
  mine.onerror = (e) => finish(e.message || t("web.engine.load", "エンジンを読み込めません"));
  mine.onmessage = ({ data }: MessageEvent<ExportReply>) => {
    if (data.type === "progress") report(data);
    else {
      if (data.type === "done" && data.data) download(output, data.data);
      finish(data.type === "failed" ? data.error : null);
    }
  };
  try {
    const params = JSON.stringify({ params: await command("get_params", {}) });
    mine.postMessage({ type: "start", file, params, target: targetAt(output) } satisfies ExportRequest);
  } catch (e) {
    finish(String(e));
  }
}

// ---- @tauri-apps/api/core ----
export async function invoke<T>(cmd: string, args: Record<string, any> = {}): Promise<T> {
  switch (cmd) {
    case "get_frame": {
      if (frame.byteLength < 24) return frame as T;
      const id = Number(new DataView(frame).getBigUint64(0, true));
      return (id > args.after ? frame : new ArrayBuffer(0)) as T;
    }
    case "list_cameras":
      return (await cameraNames()) as T;
    case "open_source":
      return (await openSource(args)) as T;
    case "get_stats":
      // 止まった理由を状態表示に出し続ける
      if (dead && lastStats) return { ...lastStats, error: dead } as T;
      return (lastStats = { ...(await command(cmd, args)), video_path: videoPath() }) as T;
    case "get_playback":
      return playback() as T;
    case "playback_mode":
      return (await setMode(args.mode)) as T;
    case "playback_seek":
      return (await seek(args.seconds)) as T;
    case "start_export":
      return (await startExport(args as { input: string; output: string })) as T;
    case "cancel_export":
      return exporter?.postMessage({ type: "cancel" } satisfies ExportRequest) as T;
    default:
      return command(cmd, args);
  }
}

// ---- @tauri-apps/api/event ----
// 届くのは書き出しの進みだけ (デバッグログは Web 版にはない)
export async function listen<T>(event: string, handler: (e: { payload: T }) => void) {
  const f = handler as unknown as (e: { payload: Progress }) => void;
  if (event === "export-progress") progressHandlers.add(f);
  return () => void progressHandlers.delete(f);
}

// ---- @tauri-apps/api/webview, @tauri-apps/api/window ----
export const getCurrentWebview = () => ({ onDragDropEvent: async (handler: Parameters<typeof onDrop>[0]) => onDrop(handler) });
export const getCurrentWindow = () => ({
  async setFullscreen(on: boolean) {
    if (on) {
      await document.documentElement.requestFullscreen();
      // できるブラウザでは、Esc を全画面の終了ではなくメニューの「戻る」に使う (長押しなら終了する)
      await (navigator as { keyboard?: { lock(keys: string[]): Promise<void> } }).keyboard?.lock(["Escape"]);
    }
    else if (document.fullscreenElement) await document.exitFullscreen();
  },
});

// ---- @tauri-apps/plugin-dialog, @tauri-apps/plugin-opener ----
export const open = pickFile;
export const save = pickTarget;
export const openUrl = async (url: string) => void window.open(url, "_blank", "noopener");
