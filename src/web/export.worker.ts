// 動画の書き出し。プレビューとは別のエンジンで、全フィールドを実時間と関係なく処理する。
import {
  ALL_FORMATS, AudioSample, AudioSampleSink, AudioSampleSource, BlobSource, BufferTarget, CanvasSource, Input, Mp4OutputFormat, Output,
  StreamTarget, VideoSampleSink, getFirstEncodableAudioCodec, getFirstEncodableVideoCodec, type InputAudioTrack, type StreamTargetChunk,
} from "mediabunny";
import init, { WebEngine, WebSound } from "./pkg/rarvs_web.js";
import type { ExportReply, ExportRequest } from "./protocol.ts";

const post = (reply: ExportReply, transfer: Transferable[] = []) => self.postMessage(reply, { transfer });

// メッセージは英訳できるように、エンジンと同じ表 (en-engine.ts) で訳す
const CANCELED = "キャンセルしました";
const AUDIO_RATE = 48000;
/** 音声を映像よりこれだけ先に処理しておく [秒] */
const AHEAD = 0.5;

let canceled = false;
self.onmessage = ({ data }: MessageEvent<ExportRequest>) => {
  if (data.type === "cancel") canceled = true;
  else
    run(data).then(
      (buffer) => post({ type: "done", data: buffer }, buffer ? [buffer] : []),
      (e) => post({ type: "failed", error: e instanceof Error ? e.message : String(e) }),
    );
};

// 中止のメッセージを受け取れるように、ときどき順番を譲る
const turn = new MessageChannel();
const breathe = () =>
  new Promise<void>((next) => {
    turn.port1.onmessage = () => next();
    turn.port2.postMessage(null);
  });

/** 左右交互のステレオにする。5.1 はセンターとサラウンドを左右に混ぜる */
function stereo(sample: AudioSample): Float32Array {
  const { numberOfFrames: n, numberOfChannels: channels } = sample;
  const out = new Float32Array(n * 2);
  const plane = new Float32Array(n);
  const mix = (channel: number, left: number, right: number) => {
    sample.copyTo(plane, { format: "f32-planar", planeIndex: channel });
    for (let i = 0; i < n; i++) {
      out[2 * i] += plane[i] * left;
      out[2 * i + 1] += plane[i] * right;
    }
  };
  if (channels === 1) mix(0, 1, 1);
  else if (channels < 6) {
    mix(0, 1, 0);
    mix(1, 0, 1);
  } else {
    const k = 1 / (1 + 2 * Math.SQRT1_2);
    mix(0, k, 0);
    mix(1, 0, k);
    mix(2, k * Math.SQRT1_2, k * Math.SQRT1_2);
    mix(4, k * Math.SQRT1_2, 0);
    mix(5, 0, k * Math.SQRT1_2);
  }
  return out;
}

/** 元の動画の音声を先頭から順に処理して、書き出す動画へ足す */
class SoundTrack {
  /** 読んだ量と書いた量 [フレーム] */
  #read = 0;
  #written = 0;
  #ended = false;
  #sound: WebSound;
  #samples: AsyncGenerator<AudioSample, void, unknown>;

  constructor(
    track: InputAudioTrack,
    params: string,
    private rate: number,
    /** 動画の頭の時刻 [秒] */
    private start: number,
    /** 書き出す長さ [フレーム] */
    private length: number,
    private out: AudioSampleSource,
  ) {
    this.#sound = new WebSound(params, rate);
    this.#samples = new AudioSampleSink(track).samples();
  }

  async advance(seconds: number) {
    while (!this.#ended && this.#read < seconds * this.rate) {
      const { value: sample } = await this.#samples.next();
      if (!sample) return this.#finish();
      // 途切れている所は無音で埋め、動画の頭より前と重なる所は捨てる
      const at = Math.round((sample.timestamp - this.start) * this.rate);
      const data = stereo(sample);
      sample.close();
      if (at > this.#read) await this.#process(new Float32Array((Math.min(at, this.length) - this.#read) * 2));
      await this.#process(data.subarray(Math.max(0, this.#read - at) * 2));
    }
  }

  levels = (field: number) => this.#sound.levels(field);

  async #process(data: Float32Array) {
    if (!data.length) return;
    this.#read += data.length / 2;
    await this.#write(this.#sound.process(data));
  }

  async #finish() {
    this.#ended = true;
    await this.#write(this.#sound.finish());
    this.out.close();
  }

  async #write(data: Float32Array) {
    data = data.slice(0, Math.max(0, this.length - this.#written) * 2);
    if (!data.length) return;
    const sample = new AudioSample({
      data: data as Float32Array<ArrayBuffer>,
      format: "f32",
      numberOfChannels: 2,
      sampleRate: this.rate,
      timestamp: this.#written / this.rate,
    });
    this.#written += data.length / 2;
    await this.out.add(sample);
    sample.close();
  }

  /** 映像が終わったので、残りを書いて閉じる */
  async end() {
    await this.advance(this.length / this.rate);
    if (!this.#ended) await this.#finish();
    await this.#samples.return();
  }
}

/** 中止や失敗のときは、選んだファイルに書きかけを残さない */
async function fileTarget(handle: FileSystemFileHandle) {
  const file = await handle.createWritable();
  let keep = false;
  const stream = new WritableStream<StreamTargetChunk>({
    write: (chunk) => file.write(chunk as FileSystemWriteChunkType),
    close: () => (keep ? file.close() : file.abort()),
    abort: () => file.abort(),
  });
  return { target: new StreamTarget(stream, { chunked: true }), keep: () => (keep = true) };
}

async function run({ file, params, target: handle }: ExportRequest & { type: "start" }): Promise<ArrayBuffer | null> {
  if (typeof VideoEncoder === "undefined" || typeof VideoDecoder === "undefined") throw "このブラウザでは動画を書き出せません";
  using input = new Input({ source: new BlobSource(file), formats: ALL_FORMATS });
  const video = (await input.canRead()) ? await input.getPrimaryVideoTrack() : null;
  if (!video || !(await video.canDecode())) throw "この動画の形式は読み込めません";
  // 映像の頭に揃える (音声の頭は、AAC の余白で負の時刻になることがある)
  const start = await video.getFirstTimestamp();
  const seconds = (await video.computeDuration()) - start;

  await init();
  const engine = new WebEngine();
  engine.invoke("set_params", params);
  engine.open_video(file.name);
  const { audio: audioParams } = JSON.parse(params).params;
  const rate = 1000 / engine.period_ms();
  const total = Math.max(1, Math.floor(seconds * rate + 1e-3));

  // ---- 出力 ----
  // 最初の絵ができるまで、出力の大きさが決まらない
  const picture = new OffscreenCanvas(1, 1);
  const pictureContext = picture.getContext("2d")!;
  const screen = new OffscreenCanvas(2, 2);
  const screenContext = screen.getContext("2d", { alpha: false })!;
  const saved = handle && (await fileTarget(handle));
  const output = new Output({ format: new Mp4OutputFormat(), target: saved?.target ?? new BufferTarget() });
  let videoSource: CanvasSource | undefined;
  let sound: SoundTrack | undefined;

  async function begin(width: number, height: number) {
    [screen.width, screen.height] = [width, height];
    screenContext.imageSmoothingQuality = "high";
    // テープのノイズは圧縮しにくいので、ビットレートは高めにする
    const bitrate = Math.round(width * height * rate * 0.5);
    const codec = await getFirstEncodableVideoCodec(["avc", "av1", "vp9", "hevc"], { width, height, bitrate });
    if (!codec) throw "このブラウザでは動画を書き出せません";
    videoSource = new CanvasSource(screen, { codec, bitrate });
    output.addVideoTrack(videoSource, { frameRate: rate });

    const track = await input.getPrimaryAudioTrack();
    if (track && (await track.canDecode())) {
      const numberOfChannels = audioParams.enabled && audioParams.mono ? 1 : 2;
      const bitrate = Math.min(512, Math.max(8, audioParams.codec_kbps)) * 1000;
      const codec = (await getFirstEncodableAudioCodec(["aac", "opus"], { numberOfChannels, sampleRate: AUDIO_RATE, bitrate })) ?? "pcm-s16";
      const source = new AudioSampleSource({ codec, ...(codec !== "pcm-s16" && { bitrate }), transform: { sampleRate: AUDIO_RATE, numberOfChannels } });
      output.addAudioTrack(source);
      const sampleRate = await track.getSampleRate();
      sound = new SoundTrack(track, params, sampleRate, start, Math.round((total / rate) * sampleRate), source);
    }
    await output.start();
  }

  let written = 0;
  async function write() {
    const frame = engine.frame();
    const head = new DataView(frame.buffer, frame.byteOffset);
    const [w, h, aw, ah] = [8, 12, 16, 20].map((at) => head.getUint32(at, true));
    if (picture.width !== w || picture.height !== h) [picture.width, picture.height] = [w, h];
    pictureContext.putImageData(new ImageData(new Uint8ClampedArray(frame.buffer as ArrayBuffer, frame.byteOffset + 24, w * h * 4), w, h), 0, 0);
    // 正方画素にする (NTSC の 754×480 は 640×480)。デスクトップ版の書き出しと同じ大きさ
    if (!videoSource) await begin((Math.floor((h * aw) / ah) + 1) & ~1, h & ~1);
    screenContext.drawImage(picture, 0, 0, screen.width, screen.height);
    await videoSource!.add(written / rate, 1 / rate);
    written++;
    await sound?.advance(written / rate + AHEAD);
  }

  // ---- 1 フィールドずつ処理する ----
  const scaled = new OffscreenCanvas(1, 1).getContext("2d", { willReadFrequently: true })!;
  scaled.imageSmoothingQuality = "high";
  let shown: number | undefined;
  let field = 0;
  let reported = 0;
  const times = Array.from({ length: total }, (_, i) => start + i / rate);
  try {
    for await (const sample of new VideoSampleSink(video).samplesAtTimestamps(times)) {
      if (canceled) {
        sample?.close();
        throw CANCELED;
      }
      if (sample && sample.timestamp !== shown) {
        shown = sample.timestamp;
        const [w, h] = engine.picture_size(sample.displayWidth, sample.displayHeight);
        if (scaled.canvas.width !== w || scaled.canvas.height !== h) {
          [scaled.canvas.width, scaled.canvas.height] = [w, h];
          scaled.imageSmoothingQuality = "high";
        }
        sample.draw(scaled, 0, 0, w, h);
        engine.push_picture(new Uint8Array(scaled.getImageData(0, 0, w, h).data.buffer), w, h);
      }
      sample?.close();
      engine.set_playback("play", field / rate, seconds);
      const levels = sound?.levels(field);
      if (levels) engine.set_audio_levels(levels[0], levels[1]);
      if (engine.step()) await write();
      field++;
      const now = performance.now();
      if (now - reported > 200) {
        reported = now;
        post({ type: "progress", done: field, total });
      }
      await breathe();
    }
    // MUSE は 1 フレーム遅れるので、最後の絵をもう一度入れて押し出す
    if (engine.delayed() && engine.step()) await write();
    if (!videoSource) throw "この動画の形式は読み込めません";
    videoSource.close();
    await sound?.end();
    saved?.keep();
    await output.finalize();
  } catch (e) {
    await output.cancel().catch(() => {});
    throw e;
  }
  return output.target instanceof BufferTarget ? output.target.buffer : null;
}
