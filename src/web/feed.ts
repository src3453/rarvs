// <video> に映っている絵を、ワーカーが受け取れる速さで送る (カメラと動画で共通)
export type Picture = (bitmap: ImageBitmap) => void;

/** ワーカーが前の絵を受け取るまで次を送らない */
let busy = false;
export function pictureDone() {
  busy = false;
}

/** 次の絵が映るまで待つ。止まっている絵も、画面の大きさや置き方が変わったときのためにときどき送る */
const next = (video: HTMLVideoElement) =>
  new Promise<void>((done) => {
    // 古いブラウザにはない
    const supported = "requestVideoFrameCallback" in video;
    if (supported) video.requestVideoFrameCallback(() => done());
    setTimeout(done, supported ? 250 : 16);
  });

/** `active` が false になるまで送り続ける */
export async function feed(video: HTMLVideoElement, active: () => boolean, picture: Picture) {
  while (active()) {
    if (!busy && !video.seeking && video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA) {
      busy = true;
      try {
        const bitmap = await createImageBitmap(video);
        if (active()) picture(bitmap);
        else busy = false;
      } catch {
        busy = false;
      }
    }
    await next(video);
  }
}
