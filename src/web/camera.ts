// カメラの取り込み。絵はこのページの中のワーカーへ渡すだけで、外へは送らない。
import { t } from "#lib/i18n.svelte.ts";
import { feed, type Picture } from "./feed.ts";

type Sink = { picture: Picture; ended: () => void };

let stream: MediaStream | null = null;
/** 開いた回数。許可を待つあいだに別の入力へ切り替えたかを見分ける */
let turn = 0;

/** 許可する前は、ブラウザが名前を教えないのでこう呼ぶ */
const unnamed = () => t("web.camera.default", "既定のカメラ");

/** 名前と、getUserMedia に渡す ID。同じ名前が並ぶときは番号で分ける */
async function devices(): Promise<{ name: string; id: string }[]> {
  const found = (await navigator.mediaDevices?.enumerateDevices()) ?? [];
  const names = new Map<string, number>();
  return found
    .filter((d) => d.kind === "videoinput")
    .map((d) => {
      const name = d.label || unnamed();
      const n = (names.get(name) ?? 0) + 1;
      names.set(name, n);
      return { name: n > 1 ? `${name} (${n})` : name, id: d.deviceId };
    });
}

export const cameraNames = async () => (await devices()).map((d) => d.name);

function explain(e: unknown): string {
  switch (e instanceof DOMException ? e.name : "") {
    case "NotAllowedError":
      return t("web.camera.denied", "カメラの使用が許可されていません。ブラウザのアドレスバーから許可してください");
    case "NotFoundError":
    case "OverconstrainedError":
      return t("camera.empty", "カメラが見つかりません");
    case "NotReadableError":
      return t("web.camera.busy", "カメラを開けません。ほかのアプリが使っていないか確かめてください");
    default:
      return t("web.camera.failed", "カメラを開けません: {error}", { error: String(e) });
  }
}

/** カメラを開いて名前を返す。許可を待つあいだに別の入力へ切り替わっていたら null */
export async function openCamera(name: string, sink: Sink): Promise<string | null> {
  const mine = ++turn;
  if (!navigator.mediaDevices) throw t("web.camera.unsupported", "このブラウザではカメラを使えません");
  const id = (await devices()).find((d) => d.name === name)?.id;
  let opened: MediaStream;
  try {
    opened = await navigator.mediaDevices.getUserMedia({
      video: { deviceId: id ? { exact: id } : undefined, width: { ideal: 1280 }, height: { ideal: 720 } },
    });
  } catch (e) {
    throw explain(e);
  }
  if (mine !== turn) {
    opened.getTracks().forEach((track) => track.stop());
    return null;
  }
  stop();
  stream = opened;
  const [track] = opened.getVideoTracks();
  track.addEventListener("ended", () => {
    if (stream !== opened) return;
    stop();
    sink.ended();
  });

  const video = document.createElement("video");
  video.muted = video.playsInline = true;
  video.srcObject = opened;
  void video.play().catch(() => {});
  void feed(video, () => stream === opened, sink.picture);
  const chosen = track.getSettings().deviceId;
  return (await devices()).find((d) => d.id === chosen)?.name ?? (track.label || unnamed());
}

function stop() {
  stream?.getTracks().forEach((track) => track.stop());
  stream = null;
}

/** ほかの入力へ切り替えた */
export function closeCamera() {
  turn++;
  stop();
}
