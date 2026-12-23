// デバッグ表示。壁の付箋を押すと出て、描画・デッキ本体・通信・テープの内側の値を見せる。
import type { WebGLRenderer } from "three";
import type { SoundStats } from "./audio.ts";
import type { DeckState, HostStats, Traffic } from "./link.ts";
import { say } from "./words.ts";

/** 数字を書き換える間隔 [ミリ秒] */
const EVERY = 500;
/** グラフに残すフレーム数と、縦の範囲 [ミリ秒] */
const HISTORY = 260;
const TOP = 50;
const BUDGET = 1001 / 60;
const GRAPH_H = 44;

export interface Sources {
  traffic(): Traffic;
  sound(): SoundStats | null;
  deck(): DeckState | null;
}

const NONE = "-";
const ms = (v: number) => `${v.toFixed(1)} ms`;
const count = (v: number) => Math.round(v).toLocaleString("en-US");

export class Stats {
  private root = document.getElementById("stats") as HTMLDivElement;
  private graph = document.createElement("canvas");
  private cells = new Map<string, HTMLElement>();
  private intervals = new Float32Array(HISTORY);
  private head = 0;
  private since = 0;
  private frames = 0;
  private worst = 0;
  private cpu = 0;
  private gpuTotal = 0;
  private gpuCount = 0;
  private started = 0;
  private before: Traffic | null = null;
  private host: HostStats | null = null;
  private gl: WebGL2RenderingContext;
  private timer: { TIME_ELAPSED_EXT: number; GPU_DISJOINT_EXT: number } | null;
  private waiting: WebGLQuery[] = [];
  private running: WebGLQuery | null = null;

  constructor(
    private renderer: WebGLRenderer,
    private from: Sources,
  ) {
    this.gl = renderer.getContext() as WebGL2RenderingContext;
    this.timer = this.gl.getExtension("EXT_disjoint_timer_query_webgl2");
    // 1 フレームに何度も描く (影、本番、にじみ) ので、合計は自分で区切る
    renderer.info.autoReset = false;

    this.section(say("描画", "Rendering"), [
      ["fps", say("フレームレート", "Frame rate")],
      ["frame", say("間隔 平均 / 最大", "Interval avg / max")],
      ["cpu", "CPU"],
      ["gpu", "GPU"],
      ["size", say("解像度", "Resolution")],
      ["calls", say("描画命令", "Draw calls")],
      ["triangles", say("三角形", "Triangles")],
      ["textures", say("テクスチャ / 形状", "Textures / geometries")],
      ["heap", say("JS のメモリ", "JS heap")],
    ]);
    this.root.children[0].after(this.graph);
    this.section(say("デッキ本体", "Deck host"), [
      ["rate", say("フィールド", "Field rate")],
      ["field", say("処理 平均 / 最大", "Work avg / max")],
      ["parts", say("機構 / 音 / 映像 / 送信", "Deck / sound / picture / send")],
      ["late", say("時間切れ / 仕切り直し", "Over budget / resyncs")],
    ]);
    this.section(say("通信", "Link"), [
      ["video", say("映像", "Video")],
      ["dropped", say("捨てた映像 本体 / 画面", "Dropped host / page")],
      ["bytes", say("転送量", "Throughput")],
      ["buffer", say("音のため", "Audio buffer")],
      ["gaps", say("音の途切れ", "Audio gaps")],
    ]);
    this.section(say("テープ", "Tape"), [
      ["mode", say("動作", "Mode")],
      ["track", say("位置", "Position")],
      ["rf", say("RF レベル", "RF level")],
      ["offset", say("トラッキングのずれ", "Tracking error")],
      ["wear", say("傷み", "Wear")],
      ["ahead", say("先読み", "Read ahead")],
    ]);
    const info = this.gl.getExtension("WEBGL_debug_renderer_info");
    const name = document.createElement("p");
    name.textContent = String(this.gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : this.gl.RENDERER));
    this.root.append(name);
  }

  private section(title: string, rows: [string, string][]): void {
    const h = document.createElement("h2");
    h.textContent = title;
    const list = document.createElement("dl");
    for (const [key, label] of rows) {
      const dt = document.createElement("dt"), dd = document.createElement("dd");
      dt.textContent = label;
      dd.textContent = NONE;
      list.append(dt, dd);
      this.cells.set(key, dd);
    }
    this.root.append(h, list);
  }

  get shown(): boolean {
    return !this.root.hidden;
  }

  toggle(): void {
    this.root.hidden = !this.root.hidden;
    this.intervals.fill(0);
    this.restart(performance.now());
  }

  receive(h: HostStats): void {
    this.host = h;
  }

  private restart(now: number): void {
    this.since = now;
    this.frames = this.worst = this.cpu = this.gpuTotal = this.gpuCount = 0;
    this.before = { ...this.from.traffic() };
  }

  /** 1 フレームの始まり。`interval` は前のフレームからの時間 [ミリ秒] */
  begin(interval: number): void {
    this.renderer.info.reset();
    if (!this.shown) return;
    this.started = performance.now();
    this.frames++;
    this.worst = Math.max(this.worst, interval);
    this.intervals[this.head] = interval;
    this.head = (this.head + 1) % HISTORY;
    // 結果は数フレーム遅れて届く。詰まっているあいだは測らない
    if (this.timer && this.waiting.length < 8) {
      this.running = this.gl.createQuery();
      if (this.running) this.gl.beginQuery(this.timer.TIME_ELAPSED_EXT, this.running);
    }
  }

  /** 描き終わり */
  end(): void {
    if (this.running && this.timer) {
      this.gl.endQuery(this.timer.TIME_ELAPSED_EXT);
      this.waiting.push(this.running);
      this.running = null;
    }
    this.collect();
    if (!this.shown) return;
    const now = performance.now();
    this.cpu += now - this.started;
    this.draw();
    if (now - this.since >= EVERY) {
      this.write(now - this.since);
      this.restart(now);
    }
  }

  private collect(): void {
    if (!this.timer || !this.waiting.length) return;
    const gl = this.gl;
    // 途中で GPU の時計が乱れたら、待っているぶんは使えない
    const broken = gl.getParameter(this.timer.GPU_DISJOINT_EXT);
    while (this.waiting.length && (broken || gl.getQueryParameter(this.waiting[0], gl.QUERY_RESULT_AVAILABLE))) {
      const q = this.waiting.shift()!;
      if (!broken) {
        this.gpuTotal += gl.getQueryParameter(q, gl.QUERY_RESULT) / 1e6;
        this.gpuCount++;
      }
      gl.deleteQuery(q);
    }
  }

  private draw(): void {
    const c = this.graph;
    const scale = Math.max(1, Math.round(devicePixelRatio));
    if (c.width !== HISTORY * scale) [c.width, c.height] = [HISTORY * scale, GRAPH_H * scale];
    const g = c.getContext("2d")!;
    g.setTransform(scale, 0, 0, scale, 0, 0);
    g.clearRect(0, 0, HISTORY, GRAPH_H);
    g.fillStyle = "#8fb4c8";
    for (let i = 0; i < HISTORY; i++) {
      const h = Math.min(1, this.intervals[(this.head + i) % HISTORY] / TOP) * GRAPH_H;
      g.fillRect(i, GRAPH_H - h, 1, h);
    }
    // 1 フィールドの長さ
    const y = Math.round(GRAPH_H * (1 - BUDGET / TOP));
    g.fillStyle = "#ece7da99";
    g.fillRect(0, y, HISTORY, 1);
    g.font = '10px "Yu Gothic UI", system-ui, sans-serif';
    g.fillStyle = "#ece7da";
    g.fillText("16.7 ms", 3, y - 3);
  }

  private write(span: number): void {
    const set = (key: string, text: string) => (this.cells.get(key)!.textContent = text);
    const n = Math.max(1, this.frames), per = 1000 / span;
    const { render, memory } = this.renderer.info;
    const c = this.renderer.domElement;
    set("fps", `${(this.frames * per).toFixed(1)} fps`);
    set("frame", `${(span / n).toFixed(1)} / ${ms(this.worst)}`);
    set("cpu", ms(this.cpu / n));
    set("gpu", this.gpuCount ? ms(this.gpuTotal / this.gpuCount) : NONE);
    set("size", `${c.width} × ${c.height} (×${this.renderer.getPixelRatio().toFixed(2)})`);
    set("calls", count(render.calls));
    set("triangles", count(render.triangles));
    set("textures", `${memory.textures} / ${memory.geometries}`);
    // Chromium だけにある
    const heap = (performance as { memory?: { usedJSHeapSize: number } }).memory;
    set("heap", heap ? `${(heap.usedJSHeapSize / 1048576).toFixed(0)} MB` : NONE);

    const t = this.from.traffic(), b = this.before ?? t;
    set("video", `${((t.frames - b.frames) * per).toFixed(1)} fps`);
    set("bytes", `${(((t.bytes - b.bytes) * per) / 1048576).toFixed(1)} MB/s`);
    const s = this.from.sound();
    set("buffer", s ? ms(s.buffered * 1000) : NONE);
    set("gaps", s ? count(s.gaps) : NONE);

    const h = this.host;
    if (!h) return;
    const { host, deck } = h;
    set("rate", `${host.rate.toFixed(2)} Hz`);
    set("field", `${(host.step + host.sound + host.picture + host.send).toFixed(1)} / ${ms(host.worst)}`);
    set("parts", `${[host.step, host.sound, host.picture].map((v) => v.toFixed(1)).join(" / ")} / ${ms(host.send)}`);
    set("late", `${host.over} / ${h.resets}`);
    set("dropped", `${host.skipped} / ${t.dropped - b.dropped}`);

    const d = this.from.deck();
    set("mode", d ? `${d.mode} ×${d.speed.toFixed(2)}` : NONE);
    set("track", deck.wear === null ? NONE : deck.track.toFixed(1));
    set("rf", deck.rf === null ? NONE : `${(deck.rf * 100).toFixed(0)}%`);
    set("offset", deck.rf === null ? NONE : `${deck.offset.toFixed(3)}${deck.locked ? "" : say(" (外れ)", " (unlocked)")}`);
    set("wear", deck.wear === null ? NONE : deck.wear.toFixed(2));
    set("ahead", deck.ahead === null ? NONE : say(`${deck.ahead.toFixed(1)} 秒`, `${deck.ahead.toFixed(1)} s`));
  }
}
