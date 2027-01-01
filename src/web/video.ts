// 動画ファイルの再生。復号と時計はブラウザの <video> に任せ、映っている絵をエンジンへ送る。
import { t } from "#lib/i18n.svelte.ts";
import type { PlaybackInfo, TapeMode } from "#lib/playback.ts";
import { feed } from "./feed.ts";
import type { Clock } from "./protocol.ts";

let current: { path: string; video: HTMLVideoElement; stopped: boolean } | null = null;

const event = (target: EventTarget, name: string, failure?: string) =>
  new Promise<void>((resolve, reject) => {
    const stop = new AbortController();
    const { signal } = stop;
    target.addEventListener(name, () => (stop.abort(), resolve()), { signal });
    if (failure) target.addEventListener(failure, () => (stop.abort(), reject()), { signal });
  });

export async function openVideo(path: string, file: File, picture: (bitmap: ImageBitmap, clock: Clock) => void) {
  const video = document.createElement("video");
  // プレビューの音は鳴らさない
  video.muted = video.playsInline = true;
  video.preload = "auto";
  const url = URL.createObjectURL(file);
  video.src = url;
  try {
    await event(video, "loadeddata", "error");
    if (!video.videoWidth) throw undefined;
  } catch {
    URL.revokeObjectURL(url);
    throw t("web.video.failed", "このブラウザでは「{name}」を再生できません。MP4 (H.264) や WebM の動画を選んでください", { name: file.name });
  }
  closeVideo();
  const mine = (current = { path, video, stopped: false });
  return () => {
    void video.play().catch(() => {});
    void feed(video, () => current === mine, (bitmap) => picture(bitmap, { mode: mode(), position: video.currentTime, duration: video.duration })).then(() => {
      video.removeAttribute("src");
      video.load();
      URL.revokeObjectURL(url);
    });
  };
}

export function closeVideo() {
  current?.video.pause();
  current = null;
}

/** 開いている動画 (なければ null) */
export const videoPath = () => current?.path ?? null;

function mode(): TapeMode {
  if (!current) return "play";
  return current.stopped ? "stop" : current.video.paused || current.video.ended ? "still" : "play";
}

export function playback(): PlaybackInfo {
  const { video } = current ?? {};
  const m = mode();
  return {
    position: video?.currentTime ?? 0,
    duration: video && Number.isFinite(video.duration) ? video.duration : null,
    paused: m !== "play",
    mode: m,
    tracking: 0,
    auto_tracking: false,
  };
}

export async function setMode(next: TapeMode) {
  if (!current) return;
  current.stopped = next === "stop";
  if (next === "play") await current.video.play();
  else current.video.pause();
}

export async function seek(seconds: number) {
  if (!current) return;
  const { video } = current;
  const done = event(video, "seeked");
  video.currentTime = Math.min(Math.max(0, seconds), video.duration || 0);
  await done;
}
