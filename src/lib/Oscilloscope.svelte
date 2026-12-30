<script lang="ts">
  // 映像信号のオシロスコープ (ライン選択付きの波形モニタ)。
  // 受像機に入る直前のコンポジット信号 (帰線区間・同期・VBI のデータ込み) と、受像機の中の Y・C (復調前)・
  // Pb・Pr (復調後) を、ライン番号で選んで CRT のビームで描く。信号は複数選べて、色を分けて重ねる。
  // 表示の更新ごとに、前回より後に来たフィールドを全部受け取って蛍光面に積み重ねる (残光)。
  // 開いている間だけエンジンに信号を写してもらう。
  import { invoke } from "@tauri-apps/api/core";
  import { onDestroy, untrack } from "svelte";
  import { CrtBeam, Phosphor, DEFAULT_BEAM_COLOR } from "#lib/crtBeam.ts";
  import { engineMessage, locale, t } from "#lib/i18n.svelte.ts";
  import { scopeView } from "#lib/scopeView.svelte.ts";
  import { FFT_SIZE, powerSpectrum, toDb } from "#lib/spectrum.ts";
  import { identifyVbi, type VbiContent } from "#lib/vbiLine.ts";
  import Icon from "#lib/Icon.svelte";

  type Standard = "ntsc" | "pal";
  let { standard = "ntsc" as Standard, open = false } = $props();

  // ---- 表示設定 (localStorage に保存) ----
  type Span = "1" | "2" | "3" | "9" | "22" | "v";
  /** 信号。ビットは scope.rs と同じ */
  type Channel = "composite" | "y" | "c" | "pb" | "pr";
  type Rgb = [number, number, number];
  const CHANNELS: { id: Channel; bit: number; label: string; beam: Rgb; css: string }[] = [
    { id: "composite", bit: 1, label: "", beam: DEFAULT_BEAM_COLOR, css: "#ffe14a" },
    { id: "y", bit: 2, label: "Y", beam: [0.75, 0.75, 0.75], css: "#e8e8e8" },
    { id: "c", bit: 4, label: "C", beam: [1, 0.2, 0.9], css: "#ff78ee" },
    { id: "pb", bit: 8, label: "Pb", beam: [0.12, 0.35, 1], css: "#6ea0ff" },
    { id: "pr", bit: 16, label: "Pr", beam: [1, 0.15, 0.12], css: "#ff7468" },
  ];
  /** ボタンに付ける色 (アナログ表示のコンポジットは、これまでどおり蛍光体の緑で描く) */
  const traceCss = (c: (typeof CHANNELS)[number]) => (c.id === "composite" && analog ? "#7dff8f" : c.css);
  const channelLabel = (c: (typeof CHANNELS)[number]) => c.label || t("osc.ch.composite", "コンポジット");
  type Filter = "flat" | "lpass" | "chroma";
  /** analog = CRT ビーム (残光・輝度・フォーカス)、dso = デジタルオシロ風 (最新フィールドの細い線だけ) */
  type Mode = "analog" | "dso";
  /** wave = 続けたラインの波形、list = ラインを縦に並べた一覧 (左に第 1、右に第 2 フィールド)、fft = 選んだラインのスペクトル */
  type View = "wave" | "list" | "fft";
  type Saved = {
    view: View;
    mode: Mode;
    /** 一覧の最初のライン (第 1 フィールド) と行数 */
    listLine: Record<Standard, number>;
    rows: number;
    /** FFT に映像の区間だけを使う (false なら同期とバーストも含む 1 ライン全体) */
    fftActive: boolean;
    /** FFT を平均するフィールド数 */
    fftAverage: number;
    /** 重ねて表示する信号 */
    channels: Channel[];
    /** デコード画面に、見ているラインを重ねて表示する */
    overlay: boolean;
    line: Record<Standard, number>;
    span: Span;
    filter: Filter;
    /** 残光 [s] (見た目の明るさが 1/10 になるまで)。0 = なし、-1 = 無限 */
    persistence: number;
    fps: number;
    intensity: number;
    focus: number;
    bloom: boolean;
    /** DSO の線の太さ [CSS px] */
    dsoWidth: number;
  };
  const STORE_KEY = "vhs-oscilloscope";
  function load(): Saved {
    const d: Saved = {
      view: "wave",
      mode: "analog",
      listLine: { ntsc: 10, pal: 6 },
      rows: 16,
      fftActive: true,
      fftAverage: 8,
      channels: ["composite"],
      overlay: true,
      line: { ntsc: 21, pal: 23 },
      span: "1",
      filter: "flat",
      persistence: 0.2,
      fps: 30,
      intensity: 1,
      focus: 1.3,
      bloom: false,
      dsoWidth: 1,
    };
    try {
      return { ...d, ...JSON.parse(localStorage.getItem(STORE_KEY) ?? "{}") };
    } catch {
      return d;
    }
  }
  const saved = load();
  let view = $state<View>(saved.view === "list" || saved.view === "fft" ? saved.view : "wave");
  let mode = $state<Mode>(saved.mode === "dso" ? "dso" : "analog");
  /** CRT のビームで描くか。一覧と FFT は細い線で描く */
  const analog = $derived(view === "wave" && mode === "analog");
  let listLines = $state(saved.listLine);
  let rows = $state(saved.rows);
  let fftActive = $state(saved.fftActive !== false);
  let fftAverage = $state(saved.fftAverage);
  const known = CHANNELS.map((c) => c.id).filter((id) => Array.isArray(saved.channels) && saved.channels.includes(id));
  let channels = $state<Channel[]>(known.length ? known : ["composite"]);
  /** 表示する信号 (描く順) */
  const shown = $derived(CHANNELS.filter((c) => channels.includes(c.id)));
  const channelMask = $derived(shown.reduce((m, c) => m | c.bit, 0));
  /** 受像機の中の信号が要るか */
  const wantReceiver = $derived((channelMask & ~1) !== 0);
  /** フィルタの効く信号 (同期付きの Y とコンポジット) を見ているか */
  const filterable = $derived((channelMask & 3) !== 0);
  /** 選んだ信号を今の表示に足していく (false なら 1 つずつ切り替える) */
  let overlaid = $state(known.length > 1);
  function toggleOverlaid() {
    overlaid = !overlaid;
    if (!overlaid) channels = [shown[0].id];
  }
  function channelTip(id: Channel): string {
    if (id === "composite") return t("osc.ch.composite.title", "受像機に入る信号 (S 映像では Y + C、コンポーネントでは Y)");
    if (id === "y") return t("osc.ch.y.title", "受像機の Y/C 分離後の輝度 (同期付き)");
    if (id === "c") return t("osc.ch.c.title", "受像機の Y/C 分離後・復調前の色 (バースト付き)。コンポーネント接続にはない");
    const args = { name: id === "pb" ? "Pb" : "Pr" };
    return t("osc.ch.diff.title", "復調後の色差 {name} (ACC・彩度の調整後)。コンポーネント接続では受けた信号そのもの", args);
  }
  /** 信号を選ぶ。`add` なら今の表示に重ねる・外す (最後の 1 つは外さない) */
  function pickChannel(id: Channel, add: boolean) {
    if (!add) {
      channels = [id];
      return;
    }
    overlaid = true;
    if (!channels.includes(id)) channels = [...channels, id];
    else if (channels.length > 1) channels = channels.filter((c) => c !== id);
  }
  let overlay = $state(saved.overlay !== false);
  let lines = $state(saved.line);
  let span = $state<Span>(saved.span);
  let filter = $state<Filter>(saved.filter);
  let persistence = $state(saved.persistence);
  let fps = $state(saved.fps);
  let intensity = $state(saved.intensity);
  let focus = $state(saved.focus);
  let bloom = $state(saved.bloom === true);
  let dsoWidth = $state(saved.dsoWidth);
  $effect(() => {
    const s = JSON.stringify({ view, listLine: listLines, rows, fftActive, fftAverage, mode, channels, overlay, line: lines, span, filter, persistence, fps, intensity, focus, bloom, dsoWidth });
    try {
      localStorage.setItem(STORE_KEY, s);
    } catch {}
  });

  const TOTAL: Record<Standard, number> = { ntsc: 525, pal: 625 };
  const FIELD_RATE: Record<Standard, number> = { ntsc: 60000 / 1001, pal: 50 };
  const LS: Record<Standard, number> = { ntsc: 910, pal: 1135 };
  const total = $derived(TOTAL[standard]);
  /** 一覧の右の列は、左の列の 1 フィールド後のライン (NTSC 263、PAL 313 ライン後) */
  const FIELD_STEP: Record<Standard, number> = { ntsc: 263, pal: 313 };
  const line = $derived(Math.min(Math.max(1, (view === "list" ? listLines : lines)[standard] ?? 1), TOTAL[standard]));
  function setLine(v: number) {
    const t = TOTAL[standard];
    const n = ((((Math.round(v) - 1) % t) + t) % t) + 1;
    if (view === "list") listLines = { ...listLines, [standard]: Math.min(n, FIELD_STEP[standard] - 1) };
    else lines = { ...lines, [standard]: n };
  }

  /** 表示するライン数 */
  const count = $derived(view === "list" ? rows : span === "v" ? (standard === "ntsc" ? 263 : 313) : Number(span));

  // デコード画面のオーバーレイへ、見ているラインを知らせる
  $effect(() => {
    scopeView.active = open && overlay;
    scopeView.standard = standard;
    scopeView.line = line;
    scopeView.count = count;
  });
  onDestroy(() => {
    scopeView.active = false;
  });

  // ---- 受け取った信号 ----
  /** data は信号のビット → 1 ラインの信号 */
  type LineRec = { n: number; data: Map<number, Float32Array> };
  type FieldRec = { id: number; pal: boolean; ls: number; fs: number; mask: number; lines: LineRec[] };
  let lastId = 0;
  let hasSignal = $state(false);
  /** 選んでいるのに、今の接続にはない信号 */
  let missing = $state.raw<typeof CHANNELS>([]);
  let pickedAt = 0;
  /** ライン番号 → 最後に受け取った信号 (カーソルの読み取り用) */
  const lineCache = new Map<number, Map<number, Float32Array>>();
  let lastFs = 0;
  /** 選んだ VBI のラインの波形から見分けた中身と、最後に見分けられた時刻 */
  let content = $state<VbiContent | null>(null);
  const contents = new Map<number, { found: VbiContent | null; at: number }>();
  function learn(n: number, data: Map<number, Float32Array>, fs: number) {
    const wave = data.get(1) ?? data.get(2);
    if (!wave || !isVbi(standard, n)) return;
    const found = identifyVbi(wave, fs, standard);
    const now = performance.now();
    // 雑音で一時的に見分けられなくても、表示をちらつかせない
    if (found || now - (contents.get(n)?.at ?? 0) > 1000) contents.set(n, { found, at: now });
    if (n === line) content = contents.get(n)?.found ?? null;
  }

  function parse(ab: ArrayBuffer): FieldRec[] {
    const out: FieldRec[] = [];
    if (ab.byteLength < 4) return out;
    const dv = new DataView(ab);
    let o = 0;
    const nf = dv.getUint32(o, true);
    o += 4;
    for (let f = 0; f < nf; f++) {
      const id = Number(dv.getBigUint64(o, true));
      const pal = dv.getUint32(o + 8, true) === 1;
      const ls = dv.getUint32(o + 16, true);
      const fs = dv.getFloat32(o + 20, true);
      const nl = dv.getUint32(o + 24, true);
      const mask = dv.getUint32(o + 28, true);
      o += 32;
      const bits = CHANNELS.map((c) => c.bit).filter((b) => mask & b);
      const lines: LineRec[] = [];
      for (let k = 0; k < nl; k++) {
        const n = dv.getUint32(o, true);
        o += 4;
        const data = new Map<number, Float32Array>();
        for (const b of bits) {
          data.set(b, new Float32Array(ab, o, ls));
          o += ls * 4;
        }
        lines.push({ n, data });
      }
      out.push({ id, pal, ls, fs, mask, lines });
    }
    return out;
  }

  // ---- 縦軸 [IRE] ----
  // コンポジットと Y は同期から白の上まで、C と色差は 0 を中心に。重ねるときは両方が入る範囲にする
  const IRE_HI = $derived(filterable ? 130 : 70);
  const IRE_LO = $derived((channelMask & ~3) !== 0 ? -70 : -50);
  const GUTTER = 44;
  const FOOT = 18;
  const yOf = (ire: number, h: number) => ((IRE_HI - ire) / (IRE_HI - IRE_LO)) * (h - FOOT);

  let beamCanvas: HTMLCanvasElement | undefined = $state();
  let gridCanvas: HTMLCanvasElement | undefined = $state();
  let dsoCanvas: HTMLCanvasElement | undefined = $state();
  let beam: CrtBeam | null = null;
  /** DSO で最後に描いたフィールド (表示サイズが変わったときの描き直し用) */
  let dsoLast: FieldRec | null = null;
  let glError = $state("");

  /** 表示の 1 サンプル (フィルタ込み)。LPASS は副搬送波 1 周期ぶんの平均で色を落とす */
  function filtered(d: Float32Array, k: number, bit: number): number {
    const ls = d.length;
    const v = (i: number) => d[i < 0 ? 0 : i >= ls ? ls - 1 : i];
    if (filter === "flat" || !(bit & 3)) return v(k);
    const lp = 0.125 * v(k - 2) + 0.25 * (v(k - 1) + v(k) + v(k + 1)) + 0.125 * v(k + 2);
    return filter === "lpass" ? lp : v(k) - lp + 50;
  }

  // ---- ビームの線分を作る ----
  let segs = new Float32Array(5 * 65536);
  function grow(n: number) {
    if (n * 5 > segs.length) {
      const next = new Float32Array(Math.max(n * 5, segs.length * 2));
      next.set(segs);
      segs = next;
    }
  }

  /**
   * 1 フィールドぶんの、信号 `bit` のビームの線分を作る。戻り値は線分の数。
   * 1 画素に何サンプルも入るときは、列ごとの最小・最大を往復する点にまとめ、その列のサンプル数ぶんのエネルギーを置く
   */
  function buildField(rec: FieldRec, bit: number, energy: number, sc = beam?.scale ?? 1): number {
    if (!gridCanvas) return 0;
    const cssW = gridCanvas.clientWidth,
      cssH = gridCanvas.clientHeight;
    const x0 = GUTTER * sc;
    const pw = (cssW - GUTTER) * sc;
    const ph = cssH * sc;
    const ls = rec.ls;
    const totalSamples = count * ls;
    const yPx = (ire: number) => yOf(ire, cssH) * sc;
    // 1 ステップのエネルギー: 1 回の掃引で画面幅ぶんの光を置く (掃引の速さで明るさが変わらないように)
    const base = (energy * pw) / totalSamples;
    const perPx = totalSamples / pw;
    let n = 0;
    let px = NaN,
      py = NaN;
    const point = (x: number, y: number, e: number) => {
      if (!Number.isNaN(px)) {
        grow(n + 1);
        const o = n * 5;
        segs[o] = px;
        segs[o + 1] = py;
        segs[o + 2] = x;
        segs[o + 3] = y;
        segs[o + 4] = e;
        n++;
      }
      px = x;
      py = y;
    };
    let prevK = -2;
    for (const { n: num, data: signals } of rec.lines) {
      const data = signals.get(bit);
      if (!data) continue;
      const k = (num - line + total) % total;
      if (k >= count) continue;
      // 続いていないライン (このフィールドにない) の所ではビームを切る
      if (k !== prevK + 1) px = py = NaN;
      prevK = k;
      const start = k * ls;
      if (perPx <= 2) {
        for (let s = 0; s < ls; s++) {
          point(x0 + ((start + s) / totalSamples) * pw, yPx(filtered(data, s, bit)), base);
        }
      } else {
        // 列ごとの最小・最大
        const c0 = Math.floor((start / totalSamples) * pw);
        const c1 = Math.ceil(((start + ls) / totalSamples) * pw);
        let up = true;
        for (let c = c0; c < c1; c++) {
          const s0 = Math.max(0, Math.floor((c / pw) * totalSamples) - start);
          const s1 = Math.min(ls, Math.floor(((c + 1) / pw) * totalSamples) - start);
          if (s1 <= s0) continue;
          let lo = Infinity,
            hi = -Infinity;
          for (let s = s0; s < s1; s++) {
            const v = filtered(data, s, bit);
            if (v < lo) lo = v;
            if (v > hi) hi = v;
          }
          const e = (base * (s1 - s0)) / 2;
          const x = x0 + c + 0.5;
          if (up) {
            point(x, yPx(lo), e);
            point(x, yPx(hi), e);
          } else {
            point(x, yPx(hi), e);
            point(x, yPx(lo), e);
          }
          up = !up;
        }
      }
    }
    return n;
  }

  // ---- 取得と描画のループ ----
  let timer: ReturnType<typeof setTimeout> | null = null;
  let busy = false;
  const phosphor = new Phosphor();

  async function tick() {
    timer = null;
    if (!open) return;
    const started = performance.now();
    if (!busy && (analog ? beam : dsoCanvas)) {
      busy = true;
      try {
        const ls = LS[standard];
        // 残光があるときは、前回の更新から後のフィールドを全部受け取る (1 回に送る量は抑える)
        const between = Math.ceil(FIELD_RATE[standard] / Math.max(1, fps)) + 1;
        const budget = Math.max(1, Math.floor(2_400_000 / (count * ls * shown.length)));
        // 最新の 1 フィールドだけにすると、片方のフィールドにしかないライン (21 など) は、更新の周期が
        // フィールドの周期の整数倍のときにいつも逆のフィールドを引いて止まる。2 フィールド取って新しい方から選ぶ
        const maxFields = view !== "fft" && (!analog || persistence === 0) ? 2 : Math.min(between, budget, 16);
        const mask = channelMask;
        const [asked, first] = [view, line];
        const get = (from: number) => invoke<ArrayBuffer>("get_scope_lines", { after: lastId, channels: mask, line: from, count, maxFields });
        const parts = await Promise.all(view === "list" ? [get(first), get(first + FIELD_STEP[standard])] : [get(first)]);
        // 待っている間に信号を選び直したら、届いたものは古い選択のものなので捨てる
        if (mask === channelMask && asked === view && first === line) {
          const recs = parts.flatMap(parse).filter((r) => (r.pal ? "pal" : "ntsc") === standard);
          if (view === "list") renderList(recs);
          else if (view === "fft") renderFft(recs);
          else if (mode === "dso") renderDso(recs);
          else render(recs);
        }
      } catch {
        // エンジンが止まっている間などは次で取り直す
      } finally {
        busy = false;
      }
    }
    if (open && timer === null) {
      const period = 1000 / Math.max(1, fps);
      timer = setTimeout(tick, Math.max(0, period - (performance.now() - started)));
    }
  }

  function render(recs: FieldRec[]) {
    if (!beam) return;
    if (beam.resize()) drawGrid();
    beam.sigma = focus;
    beam.bloom = bloom;
    // 選んだラインの入っているフィールドだけが光る (ライン選択の掃引)
    let lit = ingest(recs);
    if (persistence === 0) lit = lit.slice(-1);
    if (lit.length) hasSignal = true;

    // 残光: 蛍光面を減衰させてから、届いたフィールドを足す (光の合計を本数で分ける)
    const { decay, gain } = phosphor.step(lit.length > 0, persistence, beam.gamma, Math.max(0.25, 2.5 / fps));
    beam.fade(decay);
    for (const r of lit) {
      for (const c of shown) {
        beam.color = c.beam;
        beam.drawBeam(segs, buildField(r, c.bit, (intensity * gain) / Math.max(1, lit.length)));
      }
    }
    beam.present();
  }

  /** 受け取ったフィールドの記録を取り込み、選んだラインの入っているもの (`all` なら信号のあるもの全部) だけ返す */
  function ingest(recs: FieldRec[], all = false): FieldRec[] {
    for (const r of recs) {
      // 番号が戻った (エンジンの作り直し) ときもそのまま追う
      lastId = r.id < lastId && r === recs[0] ? r.id : Math.max(lastId, r.id);
      lastFs = r.fs;
      for (const l of r.lines) lineCache.set(l.n, l.data);
      for (const l of r.lines) if (view === "list" || l.n === line) learn(l.n, l.data, r.fs);
    }
    // 選んだ直後は、エンジンが写し始める前のフィールドが届くので判定しない
    if (recs.length && performance.now() - pickedAt > 500) missing = shown.filter((c) => !(recs[recs.length - 1].mask & c.bit));
    return recs.filter((r) => r.mask && r.lines.some((l) => all || (l.n - line + total) % total < count));
  }

  // ---- DSO 表示 (CRT エミュレーションなし): 最新のフィールドを細い線で描くだけ ----
  function renderDso(recs: FieldRec[]) {
    const lit = ingest(recs);
    if (lit.length) {
      hasSignal = true;
      dsoLast = lit[lit.length - 1];
    }
    drawDso();
  }

  function drawDso() {
    if (!dsoCanvas) return;
    const { ctx } = fitGrid(dsoCanvas);
    if (!dsoLast) return;
    for (const c of shown) strokeField(ctx, dsoLast, c);
  }

  // ---- 一覧: ラインを縦に並べる ----
  const ROW_H = 36;
  /** ラベルの幅 */
  const LIST_LABEL = 150;
  /** 一覧の `col` 列 `row` 行のライン番号 */
  const listNumber = (col: number, row: number) => ((line - 1 + row + col * FIELD_STEP[standard]) % total) + 1;
  /** 一覧の中の IRE → 行の上端からの位置 */
  const listY = (ire: number) => 2 + ((IRE_HI - ire) / (IRE_HI - IRE_LO)) * (ROW_H - 4);

  function renderList(recs: FieldRec[]) {
    if (ingest(recs, true).length) hasSignal = true;
    drawList();
  }

  function drawList() {
    if (!dsoCanvas) return;
    const { ctx, w } = fitGrid(dsoCanvas);
    ctx.font = "11px 'Segoe UI', sans-serif";
    ctx.textBaseline = "middle";
    ctx.lineJoin = "round";
    for (let col = 0; col < 2; col++) {
      const x0 = (col * w) / 2;
      const pw = w / 2 - LIST_LABEL - 8;
      for (let row = 0; row < rows; row++) {
        const n = listNumber(col, row);
        const top = row * ROW_H;
        ctx.fillStyle = "rgba(255,210,120,0.95)";
        ctx.fillText(String(n), x0 + 6, top + ROW_H / 2);
        ctx.fillStyle = "rgba(255,255,255,0.6)";
        ctx.fillText(lineLabel(standard, n, contents.get(n)?.found ?? null), x0 + 32, top + ROW_H / 2, LIST_LABEL - 36);
        const data = lineCache.get(n);
        if (!data) continue;
        for (const c of shown) {
          const d = data.get(c.bit);
          if (!d) continue;
          ctx.strokeStyle = c.css;
          ctx.lineWidth = dsoWidth;
          ctx.beginPath();
          for (let k = 0; k < d.length; k++) ctx.lineTo(x0 + LIST_LABEL + (k / d.length) * pw, top + listY(filtered(d, k, c.bit)));
          ctx.stroke();
        }
      }
    }
  }

  // ---- FFT: 選んだラインのスペクトル ----
  const DB_HI = 10;
  const DB_LO = -90;
  const dbY = (db: number, h: number) => ((DB_HI - db) / (DB_HI - DB_LO)) * (h - FOOT);
  /** 信号のビット → 平均したパワースペクトル */
  const spectra = new Map<number, Float64Array>();

  function renderFft(recs: FieldRec[]) {
    const [from, len] = fftActive ? (standard === "pal" ? [186, 922] : [135, 754]) : [0, LS[standard]];
    for (const r of ingest(recs)) {
      hasSignal = true;
      for (const c of shown) {
        const waves = r.lines.flatMap((l) => l.data.get(c.bit) ?? []);
        if (!waves.length) continue;
        const now = new Float64Array(FFT_SIZE / 2 + 1);
        for (const d of waves) {
          const p = powerSpectrum(Float64Array.from({ length: len }, (_, k) => filtered(d, from + k, c.bit)));
          for (let k = 0; k < now.length; k++) now[k] += p[k] / waves.length;
        }
        const old = spectra.get(c.bit);
        if (old) for (let k = 0; k < now.length; k++) now[k] = old[k] + (now[k] - old[k]) / Math.max(1, fftAverage);
        spectra.set(c.bit, now);
      }
    }
    drawFft();
  }

  function drawFft() {
    if (!dsoCanvas) return;
    const { ctx, w, h } = fitGrid(dsoCanvas);
    ctx.beginPath();
    ctx.rect(GUTTER, 0, w - GUTTER, h - FOOT);
    ctx.clip();
    ctx.lineWidth = dsoWidth;
    ctx.lineJoin = "round";
    for (const c of shown) {
      const p = spectra.get(c.bit);
      if (!p) continue;
      ctx.strokeStyle = c.css;
      ctx.beginPath();
      p.forEach((v, k) => ctx.lineTo(GUTTER + (k / (p.length - 1)) * (w - GUTTER), dbY(toDb(v), h)));
      ctx.stroke();
    }
  }

  /** 細い線の表示を、持っている信号から描き直す */
  function redraw() {
    if (view === "list") drawList();
    else if (view === "fft") drawFft();
    else if (mode === "dso") drawDso();
  }

  function strokeField(ctx: CanvasRenderingContext2D, rec: FieldRec, c: (typeof CHANNELS)[number]) {
    const n = buildField(rec, c.bit, 0, 1);
    ctx.strokeStyle = c.css;
    ctx.lineWidth = dsoWidth;
    ctx.lineJoin = "round";
    ctx.lineCap = "round";
    ctx.beginPath();
    let ex = NaN,
      ey = NaN;
    for (let i = 0; i < n; i++) {
      const o = i * 5;
      // 線分の始点が前の終点と違えばビームが切れている所
      if (segs[o] !== ex || segs[o + 1] !== ey) ctx.moveTo(segs[o], segs[o + 1]);
      ex = segs[o + 2];
      ey = segs[o + 3];
      ctx.lineTo(ex, ey);
    }
    ctx.stroke();
  }

  function clearScreen() {
    beam?.clear();
    beam?.present();
    dsoLast = null;
    spectra.clear();
    if (dsoCanvas) fitGrid(dsoCanvas);
  }

  // 開閉だけに反応する (tick が読む設定値を依存に入れると、設定を変えるたびにループが増える)
  $effect(() => {
    const active = open;
    untrack(() => {
      invoke("set_scope_active", { active, who: 1 }).catch(() => {});
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      if (active) {
        lastId = 0;
        hasSignal = false;
        phosphor.reset();
        timer = setTimeout(tick, 0);
      }
    });
  });

  // Y・C・Pb・Pr を見ている間だけ、受像機の中の信号も写してもらう
  $effect(() => {
    invoke("set_scope_active", { active: open && wantReceiver, who: 4 }).catch(() => {});
  });

  // ビームの描画先 (アナログ表示で開いているときだけ作る)
  $effect(() => {
    if (!open || !analog || !beamCanvas) return;
    try {
      beam = new CrtBeam(beamCanvas);
      beam.resize();
      glError = "";
    } catch (e) {
      glError = String(e);
      beam = null;
    }
    return () => {
      beam?.dispose();
      beam = null;
    };
  });

  onDestroy(() => {
    if (timer) clearTimeout(timer);
    invoke("set_scope_active", { active: false, who: 1 }).catch(() => {});
    invoke("set_scope_active", { active: false, who: 4 }).catch(() => {});
  });

  // 方式・ライン・範囲・フィルタを変えたら蛍光面を消す
  $effect(() => {
    void standard;
    void line;
    void span;
    void filter;
    void mode;
    void view;
    void rows;
    void fftActive;
    void channelMask;
    lineCache.clear();
    content = null;
    contents.clear();
    spectra.clear();
    untrack(() => {
      // 止まっている間でも、持っているフィールドから描き直す
      lastId = 0;
      clearScreen();
    });
  });
  $effect(() => {
    void channelMask;
    untrack(() => {
      hasSignal = false;
      missing = [];
      pickedAt = performance.now();
    });
  });

  // ---- 目盛り ----
  /** 映像でも同期でもなく、データや試験信号の載るライン */
  function isVbi(std: Standard, n: number): boolean {
    return std === "ntsc" ? (n >= 10 && n <= 21) || (n >= 273 && n <= 284) : (n >= 6 && n <= 23) || (n >= 319 && n <= 335);
  }

  function contentLabel(std: Standard, c: VbiContent | null): string {
    switch (c) {
      case "blank": return t("osc.vbiBlank", "VBI (信号なし)");
      case "caption": return t("osc.captionLine", "字幕 (EIA-608)");
      case "vitc": return "VITC";
      case "vitsComposite": return std === "pal" ? t("osc.itsComposite", "ITS 合成試験信号") : t("osc.vitsComposite", "VITS 合成試験信号");
      case "vitsMultiburst": return std === "pal" ? t("osc.itsMultiburst", "ITS マルチバースト") : t("osc.vitsMultiburst", "VITS マルチバースト");
      case "virs": return t("osc.virs", "VIRS (色の基準信号)");
      case "cgms": return "CGMS-A";
      case "wss": return "WSS";
      case "teletext": return t("osc.vbiTeletext", "VBI (文字多重)");
      case "ldCode24": return t("osc.ldCode24", "LD 24 ビットコード");
      case "ldCode40": return t("osc.ldCode40", "LD 40 ビットコード");
      case "ldWhiteFlag": return t("osc.ldWhiteFlag", "LD ホワイトフラグ");
      case "halfPicture": return t("osc.halfPicture", "半ラインの映像");
      default: return "VBI";
    }
  }

  function lineLabel(std: Standard, n: number, c: VbiContent | null): string {
    if (isVbi(std, n)) return contentLabel(std, c);
    if (std === "ntsc") {
      if ((n >= 1 && n <= 3) || (n >= 7 && n <= 9) || (n >= 264 && n <= 265) || (n >= 270 && n <= 272)) return t("osc.eqPulse", "等化パルス");
      if ((n >= 4 && n <= 6) || (n >= 266 && n <= 269)) return t("osc.vsync", "垂直同期");
      if (n === 263) return t("osc.halfEq", "半ライン | 等化");
      return n <= 263 ? t("osc.field1", "第 1 フィールド") : t("osc.field2", "第 2 フィールド");
    }
    if ((n >= 1 && n <= 3) || (n >= 313 && n <= 315)) return t("osc.vsync", "垂直同期");
    if ((n >= 4 && n <= 5) || (n >= 311 && n <= 312) || (n >= 316 && n <= 318) || n >= 624) return t("osc.eqPulse", "等化パルス");
    if (n === 623) return t("osc.halfEq", "半ライン | 等化");
    return n <= 312 ? t("osc.field1", "第 1 フィールド") : t("osc.field2", "第 2 フィールド");
  }

  /** 波形の表示にして、決まったラインを見る */
  function show(n: number, s: Span) {
    if (view === "list") view = "wave";
    setLine(n);
    span = s;
  }

  /** 試験信号のラインは信号によって違うので、今の信号から探す。なければ RARVS が載せるライン 17 */
  async function showVits() {
    let found = 17;
    try {
      const ab = await invoke<ArrayBuffer>("get_scope_lines", { after: 0, channels: 1, line: 6, count: 17, maxFields: 2 });
      for (const r of parse(ab)) {
        const hit = r.lines.find((l) => {
          const d = l.data.get(1);
          return d && isVbi(standard, l.n) && identifyVbi(d, r.fs, standard) === "vitsComposite";
        });
        if (hit) found = hit.n;
      }
    } catch {
      // エンジンが止まっている間は探せない
    }
    show(found, "2");
  }

  function fitGrid(c: HTMLCanvasElement) {
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(c.clientWidth * dpr));
    const h = Math.max(1, Math.round(c.clientHeight * dpr));
    if (c.width !== w || c.height !== h) {
      c.width = w;
      c.height = h;
    }
    const ctx = c.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, c.clientWidth, c.clientHeight);
    return { ctx, w: c.clientWidth, h: c.clientHeight };
  }

  function gridLine(ctx: CanvasRenderingContext2D, color: string, x0: number, y0: number, x1: number, y1: number) {
    ctx.strokeStyle = color;
    ctx.beginPath();
    ctx.moveTo(x0, y0);
    ctx.lineTo(x1, y1);
    ctx.stroke();
  }

  function drawListGrid(ctx: CanvasRenderingContext2D, w: number) {
    ctx.lineWidth = 1;
    const fs = standard === "pal" ? 4 * 4_433_618.75 : (4 * 315e6) / 88;
    const lineUs = (LS[standard] / fs) * 1e6;
    for (let col = 0; col < 2; col++) {
      const x0 = (col * w) / 2 + LIST_LABEL;
      const pw = w / 2 - LIST_LABEL - 8;
      for (let us = 0; us < lineUs; us += 10) {
        const x = Math.round(x0 + (us / lineUs) * pw) + 0.5;
        gridLine(ctx, "rgba(255,200,80,0.13)", x, 0, x, rows * ROW_H);
      }
      for (let row = 0; row < rows; row++) {
        const zero = Math.round(row * ROW_H + listY(0)) + 0.5;
        gridLine(ctx, "rgba(255,200,80,0.2)", x0, zero, x0 + pw, zero);
        const edge = (row + 1) * ROW_H - 0.5;
        gridLine(ctx, "rgba(255,255,255,0.07)", (col * w) / 2, edge, ((col + 1) * w) / 2, edge);
      }
    }
    gridLine(ctx, "rgba(255,255,255,0.2)", Math.round(w / 2) - 0.5, 0, Math.round(w / 2) - 0.5, rows * ROW_H);
  }

  function drawFftGrid(ctx: CanvasRenderingContext2D, w: number, h: number) {
    ctx.font = "10px 'Segoe UI', sans-serif";
    ctx.lineWidth = 1;
    ctx.textBaseline = "middle";
    ctx.textAlign = "right";
    for (let db = DB_HI; db >= DB_LO; db -= 10) {
      const y = Math.round(dbY(db, h)) + 0.5;
      gridLine(ctx, db === 0 ? "rgba(255,200,80,0.45)" : "rgba(255,200,80,0.16)", GUTTER, y, w, y);
      ctx.fillStyle = "rgba(255,210,120,0.75)";
      if (db % 20 === 0) ctx.fillText(String(db), GUTTER - 6, y);
    }
    ctx.textAlign = "left";
    ctx.fillText("dB", 4, 9);
    const pal = standard === "pal";
    const fsc = pal ? 4.43361875 : 315 / 88;
    const xOf = (mhz: number) => Math.round(GUTTER + (mhz / (2 * fsc)) * (w - GUTTER)) + 0.5;
    ctx.textBaseline = "alphabetic";
    ctx.textAlign = "center";
    for (let f = 0; f < 2 * fsc; f += 0.5) {
      const major = f % 1 === 0;
      gridLine(ctx, major ? "rgba(255,200,80,0.2)" : "rgba(255,200,80,0.08)", xOf(f), 0, xOf(f), h - FOOT);
      ctx.fillStyle = "rgba(255,210,120,0.7)";
      if (major) ctx.fillText(String(f), xOf(f), h - 3);
    }
    ctx.textAlign = "left";
    ctx.fillText("MHz", 4, h - 3);
    ctx.setLineDash([5, 4]);
    gridLine(ctx, "rgba(255,120,238,0.6)", xOf(fsc), 0, xOf(fsc), h - FOOT);
    ctx.setLineDash([]);
    ctx.fillStyle = "rgba(255,120,238,0.85)";
    ctx.fillText(t("osc.subcarrier", "副搬送波 {mhz} MHz", { mhz: fsc.toFixed(2) }), xOf(fsc) + 4, 11);
    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(255,255,255,0.45)";
    ctx.fillText(t("osc.fftRef", "0 dB = 100 IRE p-p の正弦波"), w - 4, 11);
  }

  function drawGrid() {
    if (!gridCanvas) return;
    const { ctx, w, h } = fitGrid(gridCanvas);
    if (view === "list") return drawListGrid(ctx, w);
    if (view === "fft") return drawFftGrid(ctx, w, h);
    const x0 = GUTTER;
    const pw = w - x0;
    const ph = h - FOOT;
    ctx.font = "10px 'Segoe UI', sans-serif";
    ctx.lineWidth = 1;
    ctx.textBaseline = "middle";
    // 縦軸
    for (let ire = IRE_LO; ire <= IRE_HI; ire += 10) {
      const y = Math.round(yOf(ire, h)) + 0.5;
      const major = ire % 20 === 0;
      ctx.strokeStyle = ire === 0 ? "rgba(255,200,80,0.45)" : major ? "rgba(255,200,80,0.25)" : "rgba(255,200,80,0.11)";
      ctx.beginPath();
      ctx.moveTo(x0, y);
      ctx.lineTo(w, y);
      ctx.stroke();
      if (major) {
        ctx.textAlign = "right";
        ctx.fillStyle = "rgba(255,210,120,0.75)";
        ctx.fillText(String(ire), x0 - 6, y);
      }
    }
    const pal = standard === "pal";
    // 色差の最大振幅 (受像機の信号のうち Pb・Pr は ±(白 - 黒) / 2)
    const diff = pal ? 50 : 46.25;
    const chroma: [number, string, string][] = channelMask & 24
      ? [
          [diff, t("osc.diffMax", "色差 100% (+{ire})", { ire: diff }), "rgba(190,170,255,0.6)"],
          [-diff, t("osc.diffMin", "色差 100% (-{ire})", { ire: diff }), "rgba(190,170,255,0.6)"],
        ]
      : [];
    const luma: [number, string, string][] = !filterable ? [] : pal
      ? [
          [100, t("osc.white700", "白 100 (700 mV)"), "rgba(255,255,255,0.5)"],
          [-300 / 7, t("osc.syncM300", "同期 -300 mV"), "rgba(255,140,140,0.6)"],
        ]
      : [
          [100, t("osc.white100", "白 100 IRE"), "rgba(255,255,255,0.5)"],
          [7.5, t("osc.setup7_5", "セットアップ 7.5"), "rgba(120,200,255,0.7)"],
          [-40, t("osc.sync40", "同期 -40 IRE"), "rgba(255,140,140,0.6)"],
        ];
    for (const [ire, label, color] of [...luma, ...chroma]) {
      const y = Math.round(yOf(ire, h)) + 0.5;
      ctx.strokeStyle = color;
      ctx.setLineDash([5, 4]);
      ctx.beginPath();
      ctx.moveTo(x0, y);
      ctx.lineTo(w, y);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = color;
      ctx.textAlign = "right";
      ctx.fillText(label, w - 4, y - 7);
    }
    ctx.fillStyle = "rgba(255,210,120,0.75)";
    ctx.textAlign = "left";
    ctx.fillText(filter === "chroma" && filterable ? "IRE (+50)" : "IRE", 4, 9);

    // 横軸
    const ls = LS[standard];
    const fs = pal ? 4 * 4_433_618.75 : (4 * 315e6) / 88;
    const n = count;
    const lineUs = (ls / fs) * 1e6;
    ctx.textBaseline = "alphabetic";
    if (n <= 3) {
      // 1 µs ごとの小目盛りと 10 µs ごとの数字、ライン内の区間 (同期・バースト・映像)
      const seg = pal
        ? { sync: 83, bs: 100, be: 140, as: 186, aw: 922 }
        : { sync: 67, bs: 76, be: 112, as: 135, aw: 754 };
      for (let l = 0; l < n; l++) {
        const xl = (k: number) => x0 + ((l * ls + k) / (n * ls)) * pw;
        const band = (a: number, b: number, color: string) => {
          ctx.fillStyle = color;
          ctx.fillRect(xl(a), ph, xl(b) - xl(a), 4);
        };
        band(0, seg.sync, "rgba(255,120,120,0.7)");
        band(seg.bs, seg.be, "rgba(255,210,80,0.8)");
        band(seg.as, seg.as + seg.aw, "rgba(120,200,255,0.5)");
        for (let t = 0; t < lineUs; t += 1) {
          const x = Math.round(xl(t * 1e-6 * fs)) + 0.5;
          const major = t % 10 === 0;
          ctx.strokeStyle = major ? "rgba(255,200,80,0.25)" : "rgba(255,200,80,0.08)";
          ctx.beginPath();
          ctx.moveTo(x, major ? 0 : ph - 6);
          ctx.lineTo(x, ph);
          ctx.stroke();
          if (major) {
            ctx.fillStyle = "rgba(255,210,120,0.7)";
            ctx.textAlign = "center";
            ctx.fillText(`${t}`, x, h - 3);
          }
        }
        if (l > 0) {
          ctx.strokeStyle = "rgba(255,255,255,0.3)";
          const x = Math.round(xl(0)) + 0.5;
          ctx.beginPath();
          ctx.moveTo(x, 0);
          ctx.lineTo(x, ph);
          ctx.stroke();
        }
      }
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(255,255,255,0.45)";
      ctx.fillText("µs", 4, h - 3);
    } else {
      // ライン番号の目盛り
      const step = n <= 22 ? 1 : n <= 60 ? 5 : 20;
      for (let l = 0; l < n; l++) {
        const num = ((line - 1 + l) % total) + 1;
        const x = Math.round(x0 + (l / n) * pw) + 0.5;
        const major = num % step === 0 || n <= 22;
        ctx.strokeStyle = major ? "rgba(255,200,80,0.2)" : "rgba(255,200,80,0.06)";
        ctx.beginPath();
        ctx.moveTo(x, major ? 0 : ph - 5);
        ctx.lineTo(x, ph);
        ctx.stroke();
        if (num % step === 0 || (n <= 22 && (n <= 12 || l % 2 === 0))) {
          ctx.fillStyle = "rgba(255,210,120,0.7)";
          ctx.textAlign = n <= 22 ? "left" : "center";
          ctx.fillText(String(num), n <= 22 ? x + 2 : x, h - 3);
        }
      }
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(255,255,255,0.45)";
      ctx.fillText(t("osc.lineAxis", "ライン"), 2, h - 3);
    }
  }

  // 開いている間は、方式・範囲・表示サイズが変わるたびに目盛りを描き直す
  $effect(() => {
    void standard;
    void span;
    void line;
    void filter;
    void channelMask;
    void view;
    void rows;
    void locale();
    if (!open || !gridCanvas) return;
    drawGrid();
    const ro = new ResizeObserver(() => {
      drawGrid();
      if (beam?.resize()) beam.present();
      redraw();
    });
    ro.observe(gridCanvas);
    return () => ro.disconnect();
  });

  // ---- カーソル読み取り ----
  let readout = $state("");
  function onMove(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    if (view === "list") {
      const [cx, cy] = [e.clientX - r.left, e.clientY - r.top];
      const col = cx < r.width / 2 ? 0 : 1;
      const row = Math.min(rows - 1, Math.floor(cy / ROW_H));
      const n = listNumber(col, row);
      const pos = (cx - (col * r.width) / 2 - LIST_LABEL) / (r.width / 2 - LIST_LABEL - 8);
      const d = lineCache.get(n);
      if (!lastFs || !d || pos < 0 || pos >= 1) {
        readout = "";
        return;
      }
      const k = Math.floor(pos * LS[standard]);
      readout =
        `${t("osc.line", "ライン")} ${n} · ${((k / lastFs) * 1e6).toFixed(2)} µs` +
        shown.map((c) => (d.has(c.bit) ? ` · ${channelLabel(c)} ${filtered(d.get(c.bit)!, k, c.bit).toFixed(1)} IRE` : "")).join("");
      return;
    }
    if (view === "fft") {
      const pos = (e.clientX - r.left - GUTTER) / (r.width - GUTTER);
      if (!lastFs || pos < 0 || pos > 1) {
        readout = "";
        return;
      }
      readout =
        `${((pos * lastFs) / 2e6).toFixed(3)} MHz` +
        shown
          .map((c) => {
            const p = spectra.get(c.bit);
            return p ? ` · ${channelLabel(c)} ${toDb(p[Math.round(pos * (p.length - 1))]).toFixed(1)} dB` : "";
          })
          .join("");
      return;
    }
    const x = e.clientX - r.left - GUTTER;
    const y = e.clientY - r.top;
    const pw = r.width - GUTTER;
    if (x < 0 || x > pw || !lastFs) {
      readout = "";
      return;
    }
    const ls = LS[standard];
    const s = (x / pw) * count * ls;
    const l = Math.floor(s / ls);
    const k = s - l * ls;
    const num = ((line - 1 + l) % total) + 1;
    const ire = IRE_HI - (y / (r.height - FOOT)) * (IRE_HI - IRE_LO);
    const d = lineCache.get(num);
    readout =
      t("osc.readout", "ライン {n} · {us} µs · カーソル {ire} IRE", { n: num, us: ((k / lastFs) * 1e6).toFixed(2), ire: ire.toFixed(1) }) +
      shown
        .map((c) => {
          const s = d?.get(c.bit);
          return s ? ` · ${channelLabel(c)} ${filtered(s, Math.floor(k), c.bit).toFixed(1)} IRE` : "";
        })
        .join("");
  }
  /** 一覧で選んだラインを波形で開く */
  function onPick(e: MouseEvent) {
    if (view !== "list") return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const n = listNumber(e.clientX - r.left < r.width / 2 ? 0 : 1, Math.min(rows - 1, Math.floor((e.clientY - r.top) / ROW_H)));
    readout = "";
    view = "wave";
    span = "1";
    setLine(n);
  }
  function onWheel(e: WheelEvent) {
    // 一覧は長いので、ホイールは縦のスクロールに使う
    if (view === "list") return;
    e.preventDefault();
    setLine(line + (e.deltaY > 0 ? 1 : -1) * (e.shiftKey ? 10 : 1));
  }
</script>

<section class="osc" class:open hidden={!open}>
  <header>
    {#if open}
      <span class="seg" role="group" aria-label={t("osc.view", "表示")}>
        <button class:on={view === "wave"} aria-pressed={view === "wave"} onclick={() => (view = "wave")} data-tip={t("osc.view.wave.title", "選んだラインから続けて波形を描く")}>{t("osc.view.wave", "波形")}</button>
        <button class:on={view === "list"} aria-pressed={view === "list"} onclick={() => (view = "list")} data-tip={t("osc.view.list.title", "ラインを縦に並べる。左が第 1 フィールド、右が第 2 フィールド。クリックしたラインを波形で開く")}>{t("osc.view.list", "一覧")}</button>
        <button class:on={view === "fft"} aria-pressed={view === "fft"} onclick={() => (view = "fft")} data-tip={t("osc.view.fft.title", "選んだラインの周波数スペクトル。2 ライン以上を選ぶと、ラインごとのスペクトルを平均する")}>FFT</button>
      </span>
      <span class="seg channels" role="group" aria-label={t("osc.channels", "信号")}>
        {#each CHANNELS as c (c.id)}
          <button
            class:on={channels.includes(c.id)}
            aria-pressed={channels.includes(c.id)}
            style:--trace={traceCss(c)}
            onclick={(e) => pickChannel(c.id, overlaid || e.shiftKey || e.ctrlKey)}
            data-tip={channelTip(c.id)}>{channelLabel(c)}</button>
        {/each}
      </span>
      <button class="overlaid" class:on={overlaid} aria-pressed={overlaid} onclick={toggleOverlaid} data-tip={t("osc.overlaid.title", "信号を複数選び、色を分けて重ねる (Shift を押しながら選んでも重なる)")}>{t("osc.overlaid", "重ねる")}</button>
      <label data-tip={t("osc.line.title", "表示を始めるライン番号 (ホイールでも変えられる。Shift で 10 ライン)")}>
        {t("osc.line", "ライン")}
        <button class="step" onclick={() => setLine(line - 1)} aria-label={t("osc.prevLine", "前のライン")}><Icon name="chevron_left" /></button>
        <input
          type="number"
          min="1"
          max={total}
          value={line}
          onchange={(e) => setLine(Number((e.target as HTMLInputElement).value))}
        />
        <button class="step" onclick={() => setLine(line + 1)} aria-label={t("osc.nextLine", "次のライン")}><Icon name="chevron_right" /></button>
      </label>
      {#if view === "list"}
      <label>
        {t("osc.rows", "行数")}
        <select bind:value={rows}>
          {#each [8, 12, 16, 22] as n (n)}<option value={n}>{n}</option>{/each}
        </select>
      </label>
      {:else}
      <span class="what">{lineLabel(standard, line, content)}</span>
      <select bind:value={span} data-tip={t("osc.span.title", "表示するライン数")}>
        <option value="1">1H</option>
        <option value="2">2H</option>
        <option value="3">3H</option>
        <option value="9">9H</option>
        <option value="22">{t("osc.span.blanking", "22H (帰線区間)")}</option>
        <option value="v">{t("osc.span.field", "1V (フィールド)")}</option>
      </select>
      {/if}
      <select bind:value={filter} disabled={!filterable} data-tip={t("osc.filter.title", "波形モニタのフィルタ (コンポジットと Y に効く)")}>
        <option value="flat">FLAT</option>
        <option value="lpass">{t("osc.filter.lpass", "LPASS (輝度)")}</option>
        <option value="chroma">CHROMA (+50 IRE)</option>
      </select>
      {#if view === "fft"}
      <select bind:value={fftActive} data-tip={t("osc.fftRange.title", "FFT に使う区間")}>
        <option value={true}>{t("osc.fftRange.active", "映像区間")}</option>
        <option value={false}>{t("osc.fftRange.line", "1 ライン全体 (同期・バースト込み)")}</option>
      </select>
      <label data-tip={t("osc.fftAverage.title", "平均するフィールド数。大きいほど雑音がならされ、変化に遅れる")}>
        {t("osc.fftAverage", "平均")}
        <select bind:value={fftAverage}>
          {#each [1, 4, 8, 32] as n (n)}<option value={n}>{n === 1 ? t("osc.none", "なし") : n}</option>{/each}
        </select>
      </label>
      {/if}
      {#if view === "wave"}
      <span class="seg" role="group" aria-label={t("osc.displayMode", "表示方式")}>
        <button class:on={mode === "analog"} onclick={() => (mode = "analog")} data-tip={t("osc.analog.title", "CRT のビームを再現 (残光・輝度・フォーカス)")}>{t("osc.analog", "アナログ")}</button>
        <button class:on={mode === "dso"} onclick={() => (mode = "dso")} data-tip={t("osc.dso.title", "デジタルオシロ風。最新のフィールドを細い線で描く (CRT エミュレーションなし)")}>DSO</button>
      </span>
      {/if}
      {#if analog}
      <label data-tip={t("osc.persistence.title", "蛍光面の残光 (見た目の明るさが 1/10 に落ちるまでの時間)")}>
        {t("osc.persistence", "残光")}
        <select bind:value={persistence}>
          <option value={0}>{t("osc.none", "なし")}</option>
          <option value={0.05}>0.05 s</option>
          <option value={0.2}>0.2 s</option>
          <option value={0.5}>0.5 s</option>
          <option value={1}>1 s</option>
          <option value={3}>3 s</option>
          <option value={-1}>{t("osc.infinite", "無限")}</option>
        </select>
      </label>
      <label data-tip={t("osc.update.title", "表示の更新の速さ。残光があれば間のフィールドもすべて積み重ねる")}>
        {t("osc.update", "更新")}
        <select bind:value={fps}>
          <option value={5}>5 fps</option>
          <option value={10}>10 fps</option>
          <option value={15}>15 fps</option>
          <option value={20}>20 fps</option>
          <option value={30}>30 fps</option>
          <option value={60}>60 fps</option>
        </select>
      </label>
      <label class="slider" data-tip={t("osc.intensity.title", "ビームの明るさ (ダブルクリックで既定値)")}>
        {t("osc.intensity", "輝度")}
        <input
          type="range"
          min="-3"
          max="3"
          step="0.05"
          value={Math.log2(intensity)}
          oninput={(e) => (intensity = 2 ** Number((e.target as HTMLInputElement).value))}
          ondblclick={() => (intensity = 1)}
        />
      </label>
      <label class="slider" data-tip={t("osc.focus.title", "ビームの太さ (ダブルクリックで既定値)")}>
        {t("osc.focus", "フォーカス")}
        <input
          type="range"
          min="0.5"
          max="4"
          step="0.05"
          bind:value={focus}
          ondblclick={() => (focus = 1.3)}
        />
      </label>
      <button class="bloom" class:on={bloom} onclick={() => (bloom = !bloom)} data-tip={t("osc.bloom.title", "光のにじみ (ブルーム) を掛ける")}>{t("osc.bloom", "ブルーム")}</button>
      {:else}
      <label class="slider" data-tip={t("osc.lineWidth.title", "線の太さ (ダブルクリックで既定値)")}>
        {t("osc.lineWidth", "線幅")}
        <input
          type="range"
          min="0.5"
          max="5"
          step="0.25"
          bind:value={dsoWidth}
          oninput={() => redraw()}
          ondblclick={() => (dsoWidth = 1)}
        />
        <span class="num">{dsoWidth.toFixed(2)} px</span>
      </label>
      {/if}
      <span class="presets">
        <button onclick={() => show(standard === "ntsc" ? 1 : 309, "22")} data-tip={t("osc.vblank.title", "垂直帰線区間")}>{t("osc.vblank", "V 帰線")}</button>
        {#if standard === "ntsc"}
          <button onclick={() => show(21, "1")} data-tip={t("osc.captions.title", "ライン 21 の字幕")}>{t("osc.captions", "字幕")}</button>
        {/if}
        <button onclick={showVits} data-tip={t("osc.vits.title", "挿入試験信号")}>{t("osc.vits", "VITS")}</button>
        <button onclick={clearScreen} data-tip={t("osc.clear.title", "表示を消す")}>{t("osc.clear", "消去")}</button>
        <button class:on={overlay} onclick={() => (overlay = !overlay)} data-tip={t("osc.onPicture.title", "見ているラインをデコード画面に重ねて表示する")}>{t("osc.onPicture", "画面に表示")}</button>
      </span>
    {/if}
  </header>
  {#if open}
    <div class="frame" style:--gutter="{GUTTER}px">
      <div class="screen" class:list={view === "list"}>
        <!-- 一覧のクリックは、ライン番号の入力と「波形」のボタンでも同じことができる -->
        <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
        <div class="stage" style:height={view === "list" ? `${rows * ROW_H}px` : "100%"} onpointermove={onMove} onpointerleave={() => (readout = "")} onwheel={onWheel} onclick={onPick}>
          <canvas class="grid" bind:this={gridCanvas}></canvas>
          {#if analog}
            <canvas class="beam" bind:this={beamCanvas}></canvas>
          {:else}
            <canvas class="dso" bind:this={dsoCanvas}></canvas>
          {/if}
        </div>
      </div>
      {#if glError}
        <div class="wait">{t("osc.beamError", "ビームを描けません: {error}", { error: engineMessage(glError) })}</div>
      {:else if missing.length}
        <div class="wait">{t("osc.missing", "今の接続には {names} がありません", { names: missing.map(channelLabel).join(" / ") })}</div>
      {:else if !hasSignal}
        <div class="wait">{t("osc.waiting", "信号を待っています… (コンポジット信号を通しているときだけ表示)")}</div>
      {/if}
      {#if readout}<div class="readout">{readout}</div>{/if}
    </div>
  {/if}
</section>

<style>
  .osc {
    border-top: 1px solid var(--line);
    background: #0c0d10;
  }
  header {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    padding: 4px 8px;
    color: var(--muted);
  }
  label {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  input[type="number"] {
    width: 58px;
  }
  .slider input {
    width: 80px;
  }
  .num {
    min-width: 4.2em;
    font-variant-numeric: tabular-nums;
  }
  .step {
    padding: 0 5px;
  }
  .what {
    color: #ffd27a;
    min-width: 9em;
  }
  .presets {
    display: flex;
    gap: 4px;
  }
  .seg {
    display: flex;
  }
  .seg button {
    padding: 1px 8px;
    border-radius: 0;
  }
  .seg button:first-child {
    border-radius: 3px 0 0 3px;
  }
  .seg button:last-child {
    border-radius: 0 3px 3px 0;
  }
  .channels button.on {
    background: var(--trace);
    color: #000;
  }
  .channels button:not(.on) {
    color: var(--trace);
  }
  .overlaid.on,
  .seg:not(.channels) button.on,
  .presets button.on,
  .bloom.on {
    background: #ffd27a;
    color: #000;
  }
  .frame {
    position: relative;
    margin: 0 8px 8px;
  }
  .screen {
    height: 260px;
    background: #000;
    border: 1px solid var(--line);
    border-radius: 3px;
    overflow: hidden;
  }
  .screen.list {
    height: auto;
    max-height: 45vh;
    overflow-y: auto;
  }
  .screen.list .stage {
    cursor: pointer;
  }
  .stage {
    position: relative;
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    display: block;
    pointer-events: none;
  }
  .beam {
    mix-blend-mode: screen;
  }
  .wait,
  .readout {
    position: absolute;
    left: calc(var(--gutter) + 8px);
    color: rgba(255, 255, 255, 0.6);
    font-size: 11px;
    pointer-events: none;
  }
  .wait {
    top: 8px;
  }
  .readout {
    top: 6px;
    background: rgba(0, 0, 0, 0.6);
    padding: 1px 6px;
    border-radius: 3px;
  }
</style>
