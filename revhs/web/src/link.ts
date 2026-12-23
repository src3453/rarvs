// デッキ本体 (revhs/host) との通信。機構の状態はすべて向こうが持ち、こちらは操作を伝えて結果を描く。

export type Mode =
  | "empty" | "loading" | "insert" | "stop" | "thread" | "unthread" | "play" | "cue" | "review" | "still"
  | "ff" | "rew" | "eject" | "out";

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
  ep: boolean;
  hifi: boolean;
}

export type Cable = "composite" | "s_video";

export interface TvState {
  power: boolean;
  video: boolean;
  channel: number;
  volume: number;
  mute: boolean;
  /** ささっている映像の線。抜けていれば null */
  cable: Cable | null;
}

export interface Card {
  id: string;
  title: string;
  note: string;
  year: number;
  seconds: number | null;
  wound: number;
  wear: number;
  plays: number;
  photo: boolean;
  folder: string;
  size: number;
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
  | "power" | "play" | "stop" | "pause" | "ff" | "rew" | "eject" | "track_up" | "track_down" | "reset" | "display";
export type TvButton = "power" | "input" | "ch_up" | "ch_down" | "vol_up" | "vol_down" | "mute";

export interface Frame {
  width: number;
  height: number;
  parity: number;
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
  state(deck: DeckState, tv: TvState, osd: string | null): void;
  shelf(s: Shelf): void;
  card(c: Card): void;
  message(text: string): void;
  sound(samples: Int16Array, levels: [number, number]): void;
  stats(s: HostStats): void;
  connected(on: boolean): void;
}

export class Link {
  private ws: WebSocket | null = null;
  private latest: Frame | null = null;
  readonly traffic: Traffic = { frames: 0, dropped: 0, bytes: 0 };

  constructor(private on: Listener) {
    this.open();
  }

  private open(): void {
    const ws = new WebSocket(`ws://${location.host}/ws`);
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      this.ws = ws;
      this.on.connected(true);
    };
    ws.onclose = () => {
      this.ws = null;
      this.on.connected(false);
      setTimeout(() => this.open(), 1500);
    };
    ws.onmessage = (e) => (typeof e.data === "string" ? this.text(JSON.parse(e.data)) : this.binary(e.data));
  }

  private text(m: any): void {
    if (m.t === "state") this.on.state(m.deck, m.tv, m.tv_osd);
    else if (m.t === "shelf") this.on.shelf(m.shelf);
    else if (m.t === "card" && m.card) this.on.card(m.card);
    else if (m.t === "stats") this.on.stats(m);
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
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(m));
  }

  deck(button: DeckButton): void {
    this.send({ t: "deck", button });
  }

  tv(button: TvButton): void {
    this.send({ t: "tv", button });
  }

  cable(to: Cable | null): void {
    this.send({ t: "cable", to });
  }

  browse(path: string): void {
    this.send({ t: "browse", path });
  }
}
