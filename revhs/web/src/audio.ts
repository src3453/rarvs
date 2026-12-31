// 部屋の音。テープの音はテレビのスピーカーから、機構の音はデッキから、操作音は触った場所から鳴らす。
import type { Camera, Vector3 } from "three";
import { Vector3 as V3 } from "three";
import cordPull from "./assets/cord.wav?url";
import crtOff from "./assets/crt-off.wav?url";
import crtOn from "./assets/crt-on.wav?url";
import keyDown from "./assets/key-down.wav?url";
import keyUp from "./assets/key-up.wav?url";
import lidClose from "./assets/lid-close.wav?url";
import lidOpen from "./assets/lid-open.wav?url";
import relay from "./assets/relay.wav?url";
import roomIr from "./assets/room-ir.wav?url";
import speakerIr from "./assets/tv-speaker-ir.wav?url";

/** 届く音声の整数の上限が表す大きさ。`host/src/server.rs` の `FULL` と同じ値にする */
const FULL = 2;
/** 出力の波形の上限 (-1 dBFS) */
const CEILING = 0.89;

// Tape: 受け取った音を少しためてから流す。左右 (テレビ) と機構の 3 チャンネル。
// Limiter: 2.7 ミリ秒先までの山を見て、上限を超えないように前もって音量を下げる
const WORKLET = `
class Limiter extends AudioWorkletProcessor {
  constructor() {
    super();
    this.size = 128; this.at = 0; this.held = 1; this.sum = this.size;
    this.wave = [0, 1].map(() => new Float32Array(this.size));
    this.want = new Float32Array(this.size).fill(1);
    this.ease = new Float32Array(this.size).fill(1);
    this.release = 1 - Math.exp(-1 / (0.15 * sampleRate));
  }
  process([input], [output]) {
    const n = output[0].length, size = this.size;
    for (let i = 0; i < n; i++) {
      const l = input[0]?.[i] ?? 0, r = (input[1] ?? input[0])?.[i] ?? 0, at = this.at;
      this.want[at] = Math.min(1, ${CEILING} / Math.max(Math.abs(l), Math.abs(r), 1e-9));
      let low = 1;
      for (let k = 0; k < size; k++) if (this.want[k] < low) low = this.want[k];
      this.held = Math.min(low, this.held + (1 - this.held) * this.release);
      this.sum += this.held - this.ease[at];
      this.ease[at] = this.held;
      this.wave[0][at] = l; this.wave[1][at] = r;
      this.at = (at + 1) % size;
      // いちばん古い音に、その音が窓にあったあいだの平均を掛ける
      const gain = this.sum / size;
      output[0][i] = this.wave[0][this.at] * gain;
      output[1][i] = this.wave[1][this.at] * gain;
    }
    // 足し引きの誤差をためない
    this.sum = this.ease.reduce((a, b) => a + b, 0);
    return true;
  }
}
registerProcessor("revhs-limiter", Limiter);

class Tape extends AudioWorkletProcessor {
  constructor() {
    super();
    this.size = 48000;
    this.ring = [0, 1, 2].map(() => new Float32Array(this.size));
    this.read = 0; this.count = 0; this.running = false; this.gain = 0; this.gaps = 0; this.blocks = 0;
    this.port.onmessage = (e) => {
      const s = e.data, n = s.length / 3;
      let w = (this.read + this.count) % this.size;
      for (let i = 0; i < n; i++) {
        for (let c = 0; c < 3; c++) this.ring[c][w] = s[i * 3 + c] * ${FULL / 32768};
        w = (w + 1) % this.size;
      }
      this.count += n;
      // 遅れがたまったら、古いぶんを飛ばす
      if (this.count > 14400) { const skip = this.count - 4800; this.read = (this.read + skip) % this.size; this.count -= skip; }
    };
  }
  process(_, outputs) {
    const [tv, deck] = outputs, n = deck[0].length;
    if (!this.running && this.count > 4320) this.running = true;
    for (let i = 0; i < n; i++) {
      const on = this.running && this.count > 0;
      if (!on && this.running) { this.running = false; this.gaps++; }
      this.gain += ((on ? 1 : 0) - this.gain) * 0.01;
      if (on) {
        this.last = [0, 1, 2].map((c) => this.ring[c][this.read]);
        this.read = (this.read + 1) % this.size; this.count--;
      }
      const v = this.last || [0, 0, 0];
      tv[0][i] = v[0] * this.gain; tv[1][i] = v[1] * this.gain; deck[0][i] = v[2] * this.gain;
    }
    if (++this.blocks % 64 === 0) this.port.postMessage({ buffered: this.count / sampleRate, gaps: this.gaps });
    return true;
  }
}
registerProcessor("revhs-tape", Tape);
`;

/** コンプレッサーのあとの音量。自動で持ち上がった小さな音 (操作音など) を、ちょうどよい大きさに戻す */
const TRIM = 0.6;

/** デッキの機構の音の大きさ。テレビを見ているあいだは、番組の音の邪魔をしないように絞る */
const DECK_GAIN = 0.75;
const DECK_GAIN_WATCHING = 0.26;

/** 水平偏向の周波数 [Hz]。NTSC の走査線は 1 秒に約 15734 本 */
const WHINE_HZ = 4.5e6 / 286;
/** ブラウン管の高周波音の大きさ。番組の音の後ろで、静かな所なら気づくくらい */
const WHINE_GAIN = 0.012;
/** 高周波音を切ってあることの印。ふだんは鳴らす */
const WHINE_OFF = "revhs-whine-off";

export interface SoundStats {
  /** 流す前にためてある長さ [秒] */
  buffered: number;
  /** ためが尽きて途切れた回数 */
  gaps: number;
}

interface Tone {
  /** 音の高さ [Hz] の始めと終わり */
  from: number;
  to?: number;
  gain: number;
  /** 消えるまでの時間 [秒] */
  decay: number;
  type?: OscillatorType;
  at?: number;
}

interface Burst {
  /** 雑音の中心の高さ [Hz] */
  hz: number;
  q?: number;
  gain: number;
  decay: number;
  attack?: number;
  at?: number;
  /** 終わりの高さ */
  to?: number;
}

/** ボタンの録音は、1 本のファイルに同じ間隔 [秒] でテイクが並ぶ。押す音と離す音は同じ順 */
const KEY_TAKES = 5;
const KEY_SLOT = 0.1;

async function load(ctx: AudioContext, url: string): Promise<AudioBuffer | null> {
  try {
    const r = await fetch(url);
    if (!r.ok) throw new Error(`${r.status} ${url}`);
    return await ctx.decodeAudioData(await r.arrayBuffer());
  } catch (e) {
    console.warn("音の素材を読めません", e);
    return null;
  }
}

export class RoomAudio {
  private ctx: AudioContext | null = null;
  private tape: AudioWorkletNode | null = null;
  private tvGain: GainNode | null = null;
  private deckGain: GainNode | null = null;
  private whine: GainNode | null = null;
  private room: ConvolverNode | null = null;
  private noise: AudioBuffer | null = null;
  private cordPull: AudioBuffer | null = null;
  private crtOn: AudioBuffer | null = null;
  private crtOff: AudioBuffer | null = null;
  private keyDown: AudioBuffer | null = null;
  private keyUp: AudioBuffer | null = null;
  /** 前に鳴らしたボタンのテイク */
  private keyTake = 0;
  private lidOpen: AudioBuffer | null = null;
  private lidClose: AudioBuffer | null = null;
  private relayClick: AudioBuffer | null = null;
  private volume = 0;
  /** テレビの電源が入っているか */
  private lit = false;
  /** ブラウン管のテレビか。液晶なら高周波音は出ない */
  private tube = true;
  private whineWanted = localStorage.getItem(WHINE_OFF) === null;
  private deckVolume = DECK_GAIN;
  private near = false;
  private muffled = false;
  /** 音を出し始めるまでは null */
  stats: SoundStats | null = null;

  constructor(
    private tvLeft: Vector3,
    private tvRight: Vector3,
    private deckAt: Vector3,
  ) {}

  /** 最初の操作で呼ぶ (ブラウザは操作の前に音を出せない) */
  async start(): Promise<void> {
    if (this.ctx) return void this.ctx.resume();
    const ctx = new AudioContext({ sampleRate: 48000, latencyHint: "interactive" });
    this.ctx = ctx;
    this.noise = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
    const d = this.noise.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;

    void load(ctx, cordPull).then((b) => (this.cordPull = b));
    void load(ctx, crtOn).then((b) => (this.crtOn = b));
    void load(ctx, crtOff).then((b) => (this.crtOff = b));
    void load(ctx, keyDown).then((b) => (this.keyDown = b));
    void load(ctx, keyUp).then((b) => (this.keyUp = b));
    void load(ctx, lidOpen).then((b) => (this.lidOpen = b));
    void load(ctx, lidClose).then((b) => (this.lidClose = b));
    void load(ctx, relay).then((b) => (this.relayClick = b));
    const speaker = load(ctx, speakerIr);

    // 部屋の音はすべて、ここで大きすぎるところを抑えてから出す
    const out = ctx.createDynamicsCompressor();
    out.threshold.value = -16;
    out.knee.value = 12;
    out.ratio.value = 4;
    out.attack.value = 0.005;
    out.release.value = 0.2;
    // 実際の居間の響き。直接音は別に鳴らすので、反射だけが入っている
    const room = ctx.createConvolver();
    this.room = room;
    void load(ctx, roomIr).then((b) => (room.buffer = b));
    const wet = ctx.createGain();
    wet.gain.value = 0.22;
    this.room.connect(wet).connect(out);
    this.dry = out;

    const url = URL.createObjectURL(new Blob([WORKLET], { type: "text/javascript" }));
    await ctx.audioWorklet.addModule(url);
    URL.revokeObjectURL(url);
    // コンプレッサーは、全体を自動で持ち上げるので、そのぶんを戻す
    const trim = ctx.createGain();
    trim.gain.value = TRIM;
    out.connect(trim).connect(new AudioWorkletNode(ctx, "revhs-limiter", { outputChannelCount: [2] })).connect(ctx.destination);
    this.tape = new AudioWorkletNode(ctx, "revhs-tape", { numberOfInputs: 0, numberOfOutputs: 2, outputChannelCount: [2, 1] });
    this.tape.port.onmessage = (e) => (this.stats = e.data);

    // テレビの小さなスピーカー
    this.tvGain = ctx.createGain();
    this.tvGain.gain.value = this.volume;
    const split = ctx.createChannelSplitter(2);
    this.tape.connect(this.tvGain, 0);
    const ir = await speaker;
    if (ir) {
      // 音量は素材のほうで合わせてある
      const box = ctx.createConvolver();
      box.normalize = false;
      box.buffer = ir;
      this.tvGain.connect(box).connect(split);
    } else this.tvGain.connect(split);
    split.connect(this.place(this.tvLeft), 0);
    split.connect(this.place(this.tvRight), 1);

    this.deckGain = ctx.createGain();
    this.deckGain.gain.value = this.deckVolume;
    this.tape.connect(this.deckGain, 1).connect(this.place(this.deckAt));

    // 水平偏向 (15.734 kHz) の鳴き。スピーカーではなく、ブラウン管のうしろのトランスから出る
    const osc = ctx.createOscillator();
    osc.frequency.value = WHINE_HZ;
    this.whine = ctx.createGain();
    this.whine.gain.value = 0;
    osc.connect(this.whine).connect(this.place(this.tvLeft.clone().lerp(this.tvRight, 0.5)));
    osc.start();
  }

  private dry: AudioNode | null = null;

  private place(at: Vector3): PannerNode {
    const p = this.ctx!.createPanner();
    p.panningModel = "HRTF";
    p.distanceModel = "inverse";
    p.refDistance = 9;
    p.rolloffFactor = 0.8;
    p.positionX.value = at.x;
    p.positionY.value = at.y;
    p.positionZ.value = at.z;
    p.connect(this.dry!);
    p.connect(this.room!);
    return p;
  }

  push(samples: Int16Array): void {
    if (this.tape && this.ctx?.state === "running") this.tape.port.postMessage(samples);
  }

  setTv(on: boolean, volume: number, mute: boolean, tube: boolean): void {
    this.tube = tube;
    this.volume = on && !mute ? (volume / 30) ** 1.6 * 2.4 : 0;
    this.lit = on;
    if (!this.ctx) return;
    this.tvGain?.gain.setTargetAtTime(this.volume, this.ctx.currentTime, 0.03);
    this.setWhine(on ? 0.5 : 0.05);
  }

  /** ブラウン管の高周波音を鳴らすか。選んだものはブラウザに残す */
  get whining(): boolean {
    return this.whineWanted;
  }

  set whining(on: boolean) {
    this.whineWanted = on;
    if (on) localStorage.removeItem(WHINE_OFF);
    else localStorage.setItem(WHINE_OFF, "1");
    this.setWhine(0.05);
  }

  /** 音量や消音とは関係なく、ブラウン管のテレビがついていれば鳴る。`ease` は変わる速さ [秒] */
  private setWhine(ease: number): void {
    if (this.ctx) this.whine?.gain.setTargetAtTime(this.lit && this.tube && this.whineWanted && !this.muffled ? WHINE_GAIN : 0, this.ctx.currentTime, ease);
  }

  /** テレビに近づいた・離れた。視点の動きに合わせてなめらかに変える */
  watch(on: boolean): void {
    this.near = on;
    this.setDeck();
  }

  /** デッキの動作音と高周波音を止めておく (配信モード) */
  set quiet(on: boolean) {
    if (this.muffled === on) return;
    this.muffled = on;
    this.setDeck();
    this.setWhine(0.05);
  }

  private setDeck(): void {
    this.deckVolume = this.muffled ? 0 : this.near ? DECK_GAIN_WATCHING : DECK_GAIN;
    if (this.ctx) this.deckGain?.gain.setTargetAtTime(this.deckVolume, this.ctx.currentTime, 0.22);
  }

  listen(camera: Camera): void {
    if (!this.ctx) return;
    const l = this.ctx.listener;
    const p = camera.getWorldPosition(new V3());
    const f = camera.getWorldDirection(new V3());
    const u = new V3(0, 1, 0).applyQuaternion(camera.quaternion);
    if (l.positionX) {
      const t = this.ctx.currentTime;
      const set = (a: AudioParam, v: number) => a.setTargetAtTime(v, t, 0.03);
      set(l.positionX, p.x), set(l.positionY, p.y), set(l.positionZ, p.z);
      set(l.forwardX, f.x), set(l.forwardY, f.y), set(l.forwardZ, f.z);
      set(l.upX, u.x), set(l.upY, u.y), set(l.upZ, u.z);
    } else {
      l.setPosition(p.x, p.y, p.z);
      l.setOrientation(f.x, f.y, f.z, u.x, u.y, u.z);
    }
  }

  // ---- 操作音 ----

  private tones(at: Vector3, tones: Tone[], bursts: Burst[] = []): void {
    const ctx = this.ctx;
    if (!ctx || ctx.state !== "running") return;
    const out = this.place(at);
    const end = Math.max(...tones.map((t) => (t.at ?? 0) + t.decay * 7), ...bursts.map((b) => (b.at ?? 0) + (b.attack ?? 0) + b.decay * 7), 0.1);
    const now = ctx.currentTime + 0.005;
    // 押すたびに少しずつ違う
    const vary = 0.96 + Math.random() * 0.08;
    for (const t of tones) {
      const o = ctx.createOscillator();
      o.type = t.type ?? "sine";
      const s = now + (t.at ?? 0);
      o.frequency.setValueAtTime(t.from * vary, s);
      if (t.to) o.frequency.exponentialRampToValueAtTime(t.to * vary, s + t.decay * 3);
      const g = ctx.createGain();
      g.gain.setValueAtTime(0, s);
      g.gain.linearRampToValueAtTime(t.gain, s + 0.001);
      g.gain.setTargetAtTime(0, s + 0.001, t.decay);
      o.connect(g).connect(out);
      o.start(s);
      o.stop(s + t.decay * 7);
    }
    for (const b of bursts) {
      const n = ctx.createBufferSource();
      n.buffer = this.noise;
      n.loop = true;
      const f = ctx.createBiquadFilter();
      f.type = "bandpass";
      const s = now + (b.at ?? 0);
      f.frequency.setValueAtTime(b.hz * vary, s);
      if (b.to) f.frequency.exponentialRampToValueAtTime(b.to * vary, s + (b.attack ?? 0) + b.decay * 3);
      f.Q.value = b.q ?? 1;
      const g = ctx.createGain();
      const a = b.attack ?? 0.0008;
      g.gain.setValueAtTime(0, s);
      g.gain.linearRampToValueAtTime(b.gain, s + a);
      g.gain.setTargetAtTime(0, s + a, b.decay);
      n.connect(f).connect(g).connect(out);
      n.start(s, Math.random());
      n.stop(s + a + b.decay * 7);
    }
    setTimeout(() => out.disconnect(), (end + 0.6) * 1000);
  }

  /** デッキの樹脂のボタン。押すたびに前と違うテイクを選び、離すときは同じテイクの続きを鳴らす */
  key(at: Vector3, down: boolean): void {
    if (down) this.keyTake = (this.keyTake + 1 + Math.floor(Math.random() * (KEY_TAKES - 1))) % KEY_TAKES;
    this.play(down ? this.keyDown : this.keyUp, at, down ? 0.46 : 0.2, this.keyTake * KEY_SLOT, KEY_SLOT);
  }

  /** リモコンのゴムのボタン */
  rubber(at: Vector3, down: boolean): void {
    this.tones(at, [{ from: down ? 170 : 210, gain: down ? 0.09 : 0.04, decay: 0.012 }], [{ hz: down ? 900 : 1500, q: 0.8, gain: down ? 0.12 : 0.05, decay: 0.008 }]);
  }

  /**
   * テレビの主電源。入れるときはスイッチと消磁の録音、切るときはボタンと、画面が消えるときのハムと高音の録音。
   * 液晶テレビは消磁もハムもなく、中のリレーが小さく鳴るだけ
   */
  mains(at: Vector3, on: boolean, tube: boolean): void {
    if (!tube) return this.play(this.relayClick, at, 0.2);
    if (on) return this.play(this.crtOn, at, 0.8);
    this.play(this.crtOff, at, 0.37);
  }

  private play(sound: AudioBuffer | null, at: Vector3, gain: number, from = 0, length?: number): void {
    const ctx = this.ctx;
    if (!ctx || !sound || ctx.state !== "running") return;
    const source = ctx.createBufferSource();
    source.buffer = sound;
    const g = ctx.createGain();
    g.gain.value = gain;
    const out = this.place(at);
    source.connect(g).connect(out);
    source.onended = () => setTimeout(() => out.disconnect(), 600);
    source.start(0, from, length);
  }

  /** デッキの電源リレー。ボタンより遅れて鳴るように、録音の頭に 0.06 秒の無音がある */
  relay(at: Vector3): void {
    this.play(this.relayClick, at, 0.42);
  }

  /** 棚からテープを抜く (となりのケースとこすれる) */
  pull(at: Vector3): void {
    this.tones(at, [{ from: 260, gain: 0.05, decay: 0.02, at: 0.17 }], [{ hz: 1500, to: 2900, q: 0.9, gain: 0.16, attack: 0.09, decay: 0.05 }, { hz: 850, gain: 0.2, decay: 0.012, at: 0.17 }]);
  }

  /** テープを棚に戻す・置く */
  put(at: Vector3): void {
    this.tones(at, [{ from: 190, to: 130, gain: 0.22, decay: 0.03, at: 0.08 }], [{ hz: 2400, to: 1300, q: 0.9, gain: 0.12, attack: 0.05, decay: 0.03 }, { hz: 1100, gain: 0.4, decay: 0.012, at: 0.08 }, { hz: 2100, gain: 0.12, decay: 0.008, at: 0.125 }]);
  }

  /** 手の中でテープが鳴る */
  rattle(at: Vector3): void {
    this.tones(at, [], [{ hz: 2300, gain: 0.10, decay: 0.008 }, { hz: 1700, gain: 0.07, decay: 0.01, at: 0.05 }]);
  }

  /** 箱を開ける・引き出す */
  box(at: Vector3): void {
    this.tones(at, [{ from: 105, gain: 0.2, decay: 0.05, at: 0.14 }], [{ hz: 420, to: 760, q: 0.7, gain: 0.35, attack: 0.10, decay: 0.07 }, { hz: 300, gain: 0.4, decay: 0.03, at: 0.2 }]);
  }

  /** 端子の抜き差し。RCA は金属の輪がこすれ、S 端子は軽い */
  plug(at: Vector3, into: boolean, metal: boolean): void {
    const hz = metal ? 2300 : 1500;
    if (into) this.tones(at, [{ from: metal ? 300 : 210, gain: 0.14, decay: 0.016, at: 0.05 }], [{ hz: hz * 1.4, q: 1.4, gain: 0.10, attack: 0.04, decay: 0.015 }, { hz, gain: 0.42, decay: 0.008, at: 0.05 }]);
    else this.tones(at, [{ from: metal ? 420 : 280, to: 200, gain: 0.10, decay: 0.012 }], [{ hz: hz * 1.2, gain: 0.32, decay: 0.007 }, { hz: hz * 1.7, q: 1.2, gain: 0.06, attack: 0.01, decay: 0.03 }]);
  }

  /** デッキの蓋を開ける・閉める。閉める音は、蓋が下りきる 0.24 秒に当たりがくるように切ってある */
  lid(at: Vector3, open: boolean): void {
    if (open) this.play(this.lidOpen, at, 0.24);
    else this.play(this.lidClose, at, 0.37);
  }

  /** リモコンを手に取る・置く */
  lift(at: Vector3, up: boolean): void {
    this.tones(at, [{ from: up ? 320 : 180, gain: 0.08, decay: 0.02 }], [{ hz: up ? 1400 : 900, gain: up ? 0.14 : 0.3, decay: 0.015 }]);
  }

  /** ひもスイッチ。0.05 秒に引く音、0.17 秒に戻る音が入っている */
  cord(at: Vector3): void {
    this.play(this.cordPull, at, 0.52);
  }

  /** 壁の付箋をめくる */
  paper(at: Vector3): void {
    this.tones(at, [], [{ hz: 2600, to: 4800, q: 0.7, gain: 0.13, attack: 0.03, decay: 0.02 }, { hz: 3600, q: 0.8, gain: 0.08, decay: 0.012, at: 0.13 }]);
  }

  /** ラベルに書く */
  pen(at: Vector3): void {
    this.tones(at, [], [{ hz: 3800, to: 3000, q: 1.5, gain: 0.05, attack: 0.02, decay: 0.03 }]);
  }
}
