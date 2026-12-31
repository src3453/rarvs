// デッキ本体 (revhs/host) との通信。機構の状態はすべて向こうが持ち、こちらは操作を伝えて結果を描く。
import { language, osd } from "./words.ts";

export type Mode =
  | "empty" | "loading" | "insert" | "stop" | "thread" | "unthread" | "play" | "cue" | "review" | "still"
  | "ff" | "rew" | "eject" | "out" | "rec" | "rec_pause";

/** テープに録画した速さ */
export type TapeSpeed = "sp" | "lp" | "ep";

/** カセットの種類 */
export type TapeFormat = "vhs" | "svhs";

export interface DeckState {
  power: boolean;
  tape: string | null;
  mode: Mode;
  carriage: number;
  thread: number;
  speed: number;
  drum: boolean;
  wound: number;
  seconds: number;
  counter: number;
  remain: number;
  display: number;
  tracking: number;
  searching: boolean;
  /** 録画の速さ (`speed` はいまの送りの速さ) */
  tape_speed: TapeSpeed;
  tape_format: TapeFormat;
  hifi: boolean;
  /** 設定のメニューを開いている */
  menu: boolean;
  /** 録画している (一時停止中と、テープを引き出しているあいだも) */
  recording: boolean;
  /** ビデオスイッチで選んでいる映像 (テープか、裏の入力端子) */
  source: "deck" | "line";
}

export type Cable = "composite" | "s_video";

/** 台に置いてあるテレビ (ブラウン管、4:3 の液晶、16:9 の液晶)。チラシと N キーは、この順に回る */
export const TV_KINDS = ["crt", "lcd", "wide"] as const;
export type TvKind = (typeof TV_KINDS)[number];
/** 16:9 の画面での 4:3 の映像の映し方: 左右を空ける、上下を切って広げる、横に引き伸ばす */
export type Fit = "normal" | "zoom" | "full";

export interface TvState {
  kind: TvKind;
  power: boolean;
  /** ビデオ (デッキ) を映している */
  video: boolean;
  channel: number;
  volume: number;
  mute: boolean;
  /** 管面の明るさ (0〜30、標準は 15) */
  brightness: number;
  /** 縦横それぞれの、枠に隠れる割合 [%]。負なら、絵のまわりに空く割合 */
  overscan: number;
  /** テレビのメニューを開いている */
  menu: boolean;
  /** ささっている映像の線。抜けていれば null */
  cable: Cable | null;
  /** 液晶テレビの Y/C 分離 */
  yc: YcMode;
  fit: Fit;
}

export type YcMode = "1d" | "2d" | "3d";

/** 配信モードで付ける、テープの劣化 (0〜100) */
export interface StreamLook {
  wear: number;
  noise: number;
  shake: number;
  fade: number;
  tracking: number;
  format: TapeFormat;
  speed: TapeSpeed;
}

/** 配信モードの設定 */
export interface StreamState {
  on: boolean;
  /** 画面だけを映すか、テレビの枠まで映すか */
  framing: "screen" | "set";
  lamp: boolean;
  /** デッキとテレビの画面表示を出す */
  osd: boolean;
  /** デッキの動作音と、ブラウン管の高周波音を出す */
  mechanism: boolean;
  repeat: boolean;
  /** `look` の劣化を付ける */
  effect: boolean;
  look: StreamLook;
  /** ほかのアプリへ送る */
  ndi: boolean;
  spout: boolean;
}

/** 送り先の様子 */
export type OutputState = { state: "off" | "starting" | "failed" } | { state: "on"; name: string };
export type Outputs = Record<"ndi" | "spout", OutputState>;

/** デッキの設定のうち、画質 (-10〜10、`noise` は 0〜3) と TBC */
export interface PictureState {
  brightness: number;
  contrast: number;
  color: number;
  tint: number;
  sharpness: number;
  noise: number;
  tbc: boolean;
}

export type SourceKind = "camera" | "window" | "ndi" | "spout";
export type WallButton = SourceKind | "up" | "down" | "enter" | "off" | "sound" | "cancel";

/** 壁の箱の液晶とランプに出すもの */
export interface WallState {
  /** 液晶に出している種類 */
  kind: SourceKind | null;
  /** 選んでいる途中。違えば、映しているものを出している */
  choosing: boolean;
  name: string | null;
  index: number;
  count: number;
  /** 選んでいる途中の、見つかった入力の名前 */
  names: string[];
  scanning: boolean;
  trouble: "unsupported" | "runtime" | "ffmpeg" | "failed" | null;
  /** 映しているものの種類と、その様子 */
  source: SourceKind | null;
  live: "waiting" | "on" | "lost" | "failed" | null;
  sound: boolean;
  /** 箱の線が、デッキの裏の入力にささっている */
  wire: boolean;
}

/** 段ボール箱から物が出てこなかったわけ */
export type Trouble = "missing" | "url" | "live" | "failed" | "unreadable";

/** 段ボール箱の様子 */
export type ParcelState =
  | { state: "empty" }
  | { state: "busy"; title: string | null; percent: number }
  | { state: "tape"; id: string }
  | { state: "error"; kind: Trouble; detail: string };

export interface Card {
  id: string;
  title: string;
  note: string;
  year: number;
  speed: TapeSpeed;
  format: TapeFormat;
  seconds: number | null;
  wound: number;
  wear: number;
  plays: number;
  photo: boolean;
  folder: string;
  size: number;
  /** 段ボール箱で取り寄せたもの */
  ordered: boolean;
}

export interface Shelf {
  path: string;
  name: string;
  parent: string | null;
  folders: { path: string; name: string }[];
  tapes: Card[];
  error: string | null;
}

export type DeckButton =
  | "power" | "play" | "stop" | "pause" | "ff" | "rew" | "eject" | "track_up" | "track_down" | "reset" | "display"
  | "rec" | "source" | "up" | "down" | "left" | "right" | "back" | "enter";
export type TvButton = "power" | "input" | "ch_up" | "ch_down" | "vol_up" | "vol_down" | "mute" | "bright_up" | "bright_down" | "menu";

export interface Frame {
  width: number;
  height: number;
  parity: number;
  /** フィールドの番号 */
  field: number;
  pixels: Uint8Array;
}

/** デッキ本体の処理時間 [ミリ秒] と、機構の内側の値 */
export interface HostStats {
  host: { rate: number; step: number; sound: number; picture: number; send: number; worst: number; over: number; skipped: number };
  resets: number;
  deck: { track: number; locked: boolean; offset: number; rf: number | null; wear: number | null; ahead: number | null };
}

/** つないでからの合計 */
export interface Traffic {
  frames: number;
  /** 描く前に次が届いて捨てた映像 */
  dropped: number;
  bytes: number;
}

export interface Listener {
  state(deck: DeckState, tv: TvState, osd: string | null, parcel: ParcelState, wall: WallState): void;
  /** 配信モードの設定と、デッキの画質 */
  stream(s: StreamState, picture: PictureState, outputs: Outputs): void;
  shelf(s: Shelf): void;
  card(c: Card): void;
  message(text: string): void;
  /** 古くなって消えた、取り寄せた動画 */
  gone(ids: string[]): void;
  /** 棚に置く録画用テープの本数が変わった */
  restock(): void;
  /** 本体の設定と覚え書きが、はじめの状態に戻った */
  reset(): void;
  sound(samples: Int16Array, levels: [number, number]): void;
  stats(s: HostStats): void;
  connected(on: boolean): void;
}

/**
 * WebSocket を持つ Worker の中身。
 *
 * 映像 1 枚 (約 1.4 MB) は細切れに届き、続きを読むたびに受け取るスレッドの手が空くのを待つ。
 * 描画と同じスレッドで受けると 1 枚に 20 ミリ秒を超え、本体が送るのを見合わせてしまう。
 * 文字列にして Worker に渡すので、外の変数や関数は使えない。
 *
 * 受け取るもの: `{ open: 接続先 }` か、送る文字列。返すもの: つながった (true)、切れた (false)、届いた中身
 */
function receiver(): void {
  let ws: WebSocket | null = null;
  self.onmessage = ({ data }: MessageEvent<string | { open: string }>) => {
    if (typeof data === "string") {
      if (ws?.readyState === WebSocket.OPEN) ws.send(data);
      return;
    }
    ws = new WebSocket(data.open);
    ws.binaryType = "arraybuffer";
    ws.onopen = () => self.postMessage(true);
    ws.onclose = () => self.postMessage(false);
    ws.onmessage = (e) => self.postMessage(e.data, { transfer: typeof e.data === "string" ? [] : [e.data] });
  };
}

export class Link {
  private worker: Worker;
  private latest: Frame | null = null;
  readonly traffic: Traffic = { frames: 0, dropped: 0, bytes: 0 };

  constructor(private on: Listener) {
    const code = URL.createObjectURL(new Blob([`(${receiver})()`], { type: "text/javascript" }));
    this.worker = new Worker(code);
    this.worker.onmessage = ({ data }: MessageEvent<boolean | string | ArrayBuffer>) => {
      if (typeof data === "string") this.text(JSON.parse(data));
      else if (typeof data === "boolean") this.turn(data);
      else this.binary(data);
    };
    this.open();
  }

  private open(): void {
    this.worker.postMessage({ open: `ws://${location.host}/ws?lang=${language}&osd=${osd.kanji ? "kanji" : "kana"}` });
  }

  private turn(on: boolean): void {
    this.on.connected(on);
    if (!on) setTimeout(() => this.open(), 1500);
  }

  private text(m: any): void {
    if (m.t === "state") {
      this.on.state(m.deck, m.tv, m.tv_osd, m.parcel, m.wall);
      if (m.stream) this.on.stream(m.stream, m.picture, m.outputs);
    }
    else if (m.t === "shelf") this.on.shelf(m.shelf);
    else if (m.t === "card" && m.card) this.on.card(m.card);
    else if (m.t === "stats") this.on.stats(m);
    else if (m.t === "gone") this.on.gone(m.ids);
    else if (m.t === "restock") this.on.restock();
    else if (m.t === "reset") this.on.reset();
    else if (m.t === "message") this.on.message(m.text);
  }

  private binary(b: ArrayBuffer): void {
    const head = new DataView(b);
    this.traffic.bytes += b.byteLength;
    if (head.getUint8(0) === 2) {
      this.on.sound(new Int16Array(b, 4), [head.getUint8(1) / 255, head.getUint8(2) / 255]);
      return;
    }
    // 描く前に次が届いたら、古いほうは捨てて受け取ったことにする
    this.traffic.frames++;
    if (this.latest) {
      this.traffic.dropped++;
      this.send({ t: "ack" });
    }
    this.latest = {
      parity: head.getUint8(1),
      field: head.getUint32(8, true),
      width: head.getUint16(4, true),
      height: head.getUint16(6, true),
      pixels: new Uint8Array(b, 12),
    };
  }

  /** 新しい映像があれば取り出す */
  take(): Frame | null {
    const f = this.latest;
    if (f) {
      this.latest = null;
      this.send({ t: "ack" });
    }
    return f;
  }

  send(m: object): void {
    this.worker.postMessage(JSON.stringify(m));
  }

  deck(button: DeckButton): void {
    this.send({ t: "deck", button });
  }

  tv(button: TvButton): void {
    this.send({ t: "tv", button });
  }

  /** テレビを取り替える */
  swap(to: TvKind): void {
    this.send({ t: "swap", to });
  }

  /** デッキとテレビの画面表示を、漢字で書くか */
  osd(kanji: boolean): void {
    this.send({ t: "osd", kanji });
  }

  cable(to: Cable | null): void {
    this.send({ t: "cable", to });
  }

  wall(button: WallButton): void {
    this.send({ t: "wall", button });
  }

  /** 壁の箱の線を、デッキの裏にさした・抜いた */
  wire(on: boolean): void {
    this.send({ t: "wire", on });
  }

  /** `light` なら、本体もテープの信号を軽い近似で計算する */
  quality(light: boolean): void {
    this.send({ t: "quality", light });
  }

  browse(path: string): void {
    this.send({ t: "browse", path });
  }
}
