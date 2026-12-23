<script lang="ts">
  // 映像波形 (IRE 目盛り) とベクトルスコープ。プレビューと同じ RGBA フレームから描く。
  // 格納中は計算しない。

  import { untrack } from "svelte";
  import { engineMessage, locale, t } from "#lib/i18n.svelte.ts";
  import { CrtBeam, DEFAULT_BEAM_COLOR } from "#lib/crtBeam.ts";
  type Standard = "ntsc" | "pal";
  let { standard = "ntsc" as Standard, open = false } = $props();

  const STORE_KEY = "vhs-scopes";
  type Saved = {
    mode: "luma" | "parade";
    /** パレードの線を R/G/B それぞれの色で描く */
    paradeRGB: boolean;
    /** 残光 [s] (見た目の明るさが 1/10 になるまで)。0 = なし、-1 = 無限 */
    persistence: number;
    fps: number;
    intensity: number;
    focus: number;
    bloom: boolean;
  };
  function load(): Saved {
    const d: Saved = {
      mode: "luma",
      paradeRGB: false,
      persistence: 0.2,
      fps: 30,
      intensity: 1,
      focus: 1.3,
      bloom: false,
    };
    try {
      return { ...d, ...JSON.parse(localStorage.getItem(STORE_KEY) ?? "{}") };
    } catch {
      return d;
    }
  }
  const saved = load();
  let mode = $state<Saved["mode"]>(saved.mode);
  let paradeRGB = $state(saved.paradeRGB === true);
  let persistence = $state(saved.persistence);
  let fps = $state(saved.fps);
  let intensity = $state(saved.intensity);
  let focus = $state(saved.focus);
  let bloom = $state(saved.bloom === true);
  $effect(() => {
    const s = JSON.stringify({ mode, paradeRGB, persistence, fps, intensity, focus, bloom });
    try {
      localStorage.setItem(STORE_KEY, s);
    } catch {}
  });

  // ---- 信号レベル (rarvs-ntsc の timing.rs と同じ値) ----
  // デコーダは Y = (IRE - 黒) / (白 - 黒) で RGB を作るので、その逆で IRE に戻す
  const LEVELS: Record<Standard, { black: number; white: number; sync: number }> = {
    ntsc: { black: 7.5, white: 100, sync: -40 },
    pal: { black: 0, white: 100, sync: -300 / 7 },
  };
  // 波形の縦軸の範囲 [IRE]
  const IRE_HI = 110;
  const IRE_LO = -10;

  // 内部解像度
  const WW = 512;
  const WH = 240;
  const VS = 256;

  let waveCanvas: HTMLCanvasElement | undefined = $state();
  let waveGrid: HTMLCanvasElement | undefined = $state();
  let vecCanvas: HTMLCanvasElement | undefined = $state();
  let vecGrid: HTMLCanvasElement | undefined = $state();

  let lastTime = 0;
  let lastDraw = 0;
  /** 直近のフレーム (設定を変えたときに描き直すため) */
  let lastFrame: { data: Uint8ClampedArray; w: number; h: number } | null = null;

  // 波形とベクトルは、オシロスコープと同じ CRT ビームのシェーダー (WebGL2) で描く
  let waveBeam: CrtBeam | null = null;
  let vecBeam: CrtBeam | null = null;
  let glError = $state("");
  $effect(() => {
    if (!open || !waveCanvas || !vecCanvas) return;
    try {
      waveBeam = new CrtBeam(waveCanvas);
      vecBeam = new CrtBeam(vecCanvas);
      waveBeam.resize();
      vecBeam.resize();
      glError = "";
    } catch (e) {
      glError = String(e);
      waveBeam?.dispose();
      vecBeam?.dispose();
      waveBeam = null;
      vecBeam = null;
    }
    return () => {
      waveBeam?.dispose();
      vecBeam?.dispose();
      waveBeam = null;
      vecBeam = null;
    };
  });

  /** IRE → 波形の縦位置 (0 = 上端, 1 = 下端) */
  const ireToFrac = (ire: number) => (IRE_HI - ire) / (IRE_HI - IRE_LO);

  // ベクトルスコープ: Cb/Cr (BT.601) を ±VEC_RANGE で枠いっぱいにする
  const VEC_RANGE = 0.6;
  const KB = 0.564;
  const KR = 0.713;
  function cbcr(r: number, g: number, b: number): [number, number] {
    const y = 0.299 * r + 0.587 * g + 0.114 * b;
    return [KB * (b - y), KR * (r - y)];
  }

  /** プレビューのループから毎フレーム呼ばれる。格納中・間引き中は何もしない */
  export function push(data: Uint8ClampedArray, w: number, h: number) {
    if (!open || !waveCanvas || !vecCanvas || !waveBeam || !vecBeam) return;
    const now = performance.now();
    if (now - lastTime < 1000 / Math.max(1, fps)) return;
    lastTime = now;
    lastFrame = { data, w, h };
    render(data, w, h);
  }

  // 8 bit 値 → 波形の行 (IRE に換算して縦軸へ)
  const rowLut = new Int32Array(256);
  let lutStd: Standard | null = null;
  function buildLut() {
    if (lutStd === standard) return;
    lutStd = standard;
    const lv = LEVELS[standard];
    for (let v = 0; v < 256; v++) {
      const ire = lv.black + (v / 255) * (lv.white - lv.black);
      rowLut[v] = Math.min(WH - 1, Math.max(0, Math.round(ireToFrac(ire) * (WH - 1))));
    }
  }

  let colLut = new Int32Array(WW);
  function buildCols(w: number, cols: number) {
    if (colLut.length < cols) colLut = new Int32Array(cols);
    for (let c = 0; c < cols; c++) colLut[c] = Math.min(w - 1, Math.floor(((c + 0.5) * w) / cols));
    return colLut;
  }

  // ---- 描画 (オシロスコープと同じ CRT ビームのシェーダー) ----
  // 走査線ごとにサンプルを線分でつなぐ。ラインの切れ目でビームを切る。
  const MAX_COLS = 512;
  const MAX_VEC_COLS = 512;
  const PARADE_COLORS: [number, number, number][] = [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ];

  let segs = new Float32Array(5 * 16384);
  function grow(n: number) {
    if (n * 5 <= segs.length) return;
    const next = new Float32Array(Math.max(n * 5, segs.length * 2));
    next.set(segs);
    segs = next;
  }

  /** 映像波形の線分を作る。ch = -1 は輝度、0..2 はパレードの R/G/B。戻り値は線分の数 */
  function buildWave(d: Uint8ClampedArray, w: number, h: number, energy: number, ch: number): number {
    buildLut();
    const plotW = waveCanvas!.clientWidth * waveBeam!.scale;
    const plotH = waveCanvas!.clientHeight * waveBeam!.scale;
    const rows = Math.ceil(h / 2);
    const cols = Math.min(w, MAX_COLS);
    const lut = buildCols(w, cols);
    let n = 0;
    if (ch >= 0) {
      const thirdW = plotW / 3;
      // 1 ラインぶんの掃引で 1/3 幅の光を置く
      const e = (energy * thirdW) / (rows * cols);
      grow(rows * cols);
      for (let y = 0; y < h; y += 2) {
        const row = y * w * 4;
        let px = NaN,
          py = NaN;
        for (let c = 0; c < cols; c++) {
          const x = ch * thirdW + ((c + 0.5) * thirdW) / cols;
          const yy = (rowLut[d[row + lut[c] * 4 + ch]] + 0.5) * (plotH / WH);
          if (!Number.isNaN(px)) {
            const o = n * 5;
            segs[o] = px;
            segs[o + 1] = py;
            segs[o + 2] = x;
            segs[o + 3] = yy;
            segs[o + 4] = e;
            n++;
          }
          px = x;
          py = yy;
        }
      }
      return n;
    }

    const stepX = plotW / cols;
    const e = (energy * plotW) / (rows * cols);
    grow(rows * cols);
    for (let y = 0; y < h; y += 2) {
      const row = y * w * 4;
      let px = NaN,
        py = NaN;
      for (let c = 0; c < cols; c++) {
        const o = row + lut[c] * 4;
        const luma = (0.299 * d[o] + 0.587 * d[o + 1] + 0.114 * d[o + 2] + 0.5) | 0;
        const x = (c + 0.5) * stepX;
        const yy = (rowLut[luma] + 0.5) * (plotH / WH);
        if (!Number.isNaN(px)) {
          const s = n * 5;
          segs[s] = px;
          segs[s + 1] = py;
          segs[s + 2] = x;
          segs[s + 3] = yy;
          segs[s + 4] = e;
          n++;
        }
        px = x;
        py = yy;
      }
    }
    return n;
  }

  /** ベクトルスコープの線分を作る。戻り値は線分の数 */
  function buildVector(d: Uint8ClampedArray, w: number, h: number, energy: number): number {
    const cols = Math.min(w, MAX_VEC_COLS);
    const lut = buildCols(w, cols);
    const rows = Math.ceil(h / 2);
    const half = VS / 2;
    const span = half - 1;
    const sx = (vecCanvas!.clientWidth * vecBeam!.scale) / VS;
    const sy = (vecCanvas!.clientHeight * vecBeam!.scale) / VS;
    const e = (energy * vecCanvas!.clientWidth * vecBeam!.scale) / (rows * cols);
    grow(rows * cols);
    let n = 0;
    for (let y = 0; y < h; y += 2) {
      const row = y * w * 4;
      let px = NaN,
        py = NaN;
      for (let c = 0; c < cols; c++) {
        const o = row + lut[c] * 4;
        const r = d[o],
          g = d[o + 1],
          b = d[o + 2];
        const yl = 0.299 * r + 0.587 * g + 0.114 * b;
        const x = (half + (KB * (b - yl)) / 255 / VEC_RANGE * span) * sx;
        const yy = (half - (KR * (r - yl)) / 255 / VEC_RANGE * span) * sy;
        if (!Number.isNaN(px)) {
          const s = n * 5;
          segs[s] = px;
          segs[s + 1] = py;
          segs[s + 2] = x;
          segs[s + 3] = yy;
          segs[s + 4] = e;
          n++;
        }
        px = x;
        py = yy;
      }
    }
    return n;
  }

  function clearScreen() {
    waveBeam?.clear();
    waveBeam?.present();
    vecBeam?.clear();
    vecBeam?.present();
    lastDraw = 0;
  }

  function render(d: Uint8ClampedArray, w: number, h: number) {
    const wb = waveBeam,
      vb = vecBeam;
    if (!wb || !vb || !waveCanvas || !vecCanvas || w < 1 || h < 1) return;
    if (wb.resize()) lastDraw = 0;
    if (vb.resize()) lastDraw = 0;
    wb.sigma = focus;
    vb.sigma = focus;
    wb.bloom = bloom;
    vb.bloom = bloom;
    vb.color = DEFAULT_BEAM_COLOR;

    const now = performance.now();
    const dt = lastDraw ? Math.min(1, (now - lastDraw) / 1000) : 1 / Math.max(1, fps);
    lastDraw = now;

    // 残光: オシロスコープと同じく、定常状態の明るさが更新の速さ・残光の長さによらないようにする
    let decay: number, gain: number;
    if (persistence === 0) {
      decay = 0;
      gain = 1;
    } else if (persistence < 0) {
      decay = 1;
      gain = 1 - Math.exp(-dt / 1.0);
    } else {
      const k = Math.LN10 * wb.gamma;
      decay = Math.exp((-dt * k) / persistence);
      gain = 1 - decay;
    }
    wb.fade(decay);
    vb.fade(decay);

    // ---- 映像波形 ----
    if (mode === "parade") {
      for (let ch = 0; ch < 3; ch++) {
        wb.color = paradeRGB ? PARADE_COLORS[ch] : DEFAULT_BEAM_COLOR;
        const n = buildWave(d, w, h, intensity * gain, ch);
        if (n) wb.drawBeam(segs, n);
      }
    } else {
      wb.color = DEFAULT_BEAM_COLOR;
      const n = buildWave(d, w, h, intensity * gain, -1);
      if (n) wb.drawBeam(segs, n);
    }
    wb.present();

    // ---- ベクトルスコープ ----
    const nv = buildVector(d, w, h, intensity * gain);
    if (nv) vb.drawBeam(segs, nv);
    vb.present();
  }

  // 方式・見た目の調整を変えたら、直近のフレームで描き直す
  $effect(() => {
    void standard;
    void mode;
    void paradeRGB;
    void persistence;
    void fps;
    void intensity;
    void focus;
    void bloom;
    untrack(() => {
      if (!waveBeam || !vecBeam) return;
      clearScreen();
      if (lastFrame) render(lastFrame.data, lastFrame.w, lastFrame.h);
    });
  });

  // ---- 目盛り (表示サイズに合わせて高解像度で描く) ----
  function fitCanvas(c: HTMLCanvasElement) {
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

  const GUTTER = 44; // 波形の左側 (IRE ラベル) の幅 [CSS px]

  function drawWaveGrid() {
    if (!waveGrid) return;
    const { ctx, w, h } = fitCanvas(waveGrid);
    const lv = LEVELS[standard];
    const x0 = GUTTER;
    const yOf = (ire: number) => Math.round(ireToFrac(ire) * (h - 1)) + 0.5;
    ctx.font = "10px 'Segoe UI', sans-serif";
    ctx.textBaseline = "middle";
    ctx.textAlign = "right";
    ctx.lineWidth = 1;

    for (let ire = IRE_LO; ire <= IRE_HI; ire += 10) {
      const y = yOf(ire);
      const major = ire % 20 === 0;
      ctx.strokeStyle = major ? "rgba(255,200,80,0.28)" : "rgba(255,200,80,0.13)";
      ctx.beginPath();
      ctx.moveTo(x0, y);
      ctx.lineTo(w, y);
      ctx.stroke();
      if (ire > IRE_LO && ire < IRE_HI && (major || ire === -10)) {
        ctx.fillStyle = "rgba(255,210,120,0.75)";
        ctx.fillText(String(ire), x0 - 6, y);
      }
    }
    // 小目盛り (2 IRE) を左端に
    ctx.strokeStyle = "rgba(255,200,80,0.35)";
    for (let ire = IRE_LO; ire <= IRE_HI; ire += 2) {
      const y = yOf(ire);
      const len = ire % 10 === 0 ? 8 : 4;
      ctx.beginPath();
      ctx.moveTo(x0, y);
      ctx.lineTo(x0 + len, y);
      ctx.stroke();
    }
    // 白・黒 (セットアップ) レベル
    const mark = (ire: number, label: string, color: string) => {
      const y = yOf(ire);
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
    };
    mark(lv.white, t("scopes.white", "白 {ire} IRE", { ire: lv.white }), "rgba(255,255,255,0.55)");
    if (lv.black !== 0) mark(lv.black, t("scopes.setup", "セットアップ {ire} IRE", { ire: lv.black }), "rgba(120,200,255,0.75)");
    else mark(0, t("scopes.black", "黒 0 IRE"), "rgba(120,200,255,0.75)");

    // 単位と方式
    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255,210,120,0.75)";
    ctx.fillText("IRE", 4, 9);
    ctx.fillStyle = "rgba(255,255,255,0.45)";
    const mv = standard === "ntsc" ? "1 IRE ≈ 7.14 mV" : "1 IRE = 7 mV";
    ctx.fillText(`${standard.toUpperCase()} · ${t("scopes.sync", "同期 {ire} IRE", { ire: lv.sync.toFixed(1) })} · ${mv}`, x0 + 12, h - 9);

    // パレードの区切り
    if (mode === "parade") {
      ctx.strokeStyle = "rgba(255,255,255,0.25)";
      for (const f of [1 / 3, 2 / 3]) {
        const x = Math.round(x0 + (w - x0) * f) + 0.5;
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, h);
        ctx.stroke();
      }
      ctx.textAlign = "center";
      const names: [string, string][] = [
        ["R", "#ff7a7a"],
        ["G", "#7aff8a"],
        ["B", "#7aa8ff"],
      ];
      names.forEach(([t, c], i) => {
        ctx.fillStyle = c;
        ctx.fillText(t, x0 + ((w - x0) * (i + 0.5)) / 3, 9);
      });
    }
  }

  function drawVecGrid() {
    if (!vecGrid) return;
    const { ctx, w, h } = fitCanvas(vecGrid);
    const cx = w / 2,
      cy = h / 2;
    const R = (Math.min(w, h) / 2) * ((VS / 2 - 1) / (VS / 2));
    const pos = (cb: number, cr: number): [number, number] => [cx + (cb / VEC_RANGE) * R, cy - (cr / VEC_RANGE) * R];
    ctx.lineWidth = 1;
    ctx.font = "10px 'Segoe UI', sans-serif";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";

    // 外周 (100% 彩度の赤までの距離) と十字
    const rFull = Math.hypot(...cbcr(1, 0, 0)) / VEC_RANGE * R;
    ctx.strokeStyle = "rgba(255,200,80,0.25)";
    ctx.beginPath();
    ctx.arc(cx, cy, rFull, 0, Math.PI * 2);
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(cx - rFull, cy);
    ctx.lineTo(cx + rFull, cy);
    ctx.moveTo(cx, cy - rFull);
    ctx.lineTo(cx, cy + rFull);
    ctx.stroke();
    // 中心付近の目盛り (10% 刻み)
    for (let i = 1; i < 10; i++) {
      const t = (rFull * i) / 10;
      ctx.beginPath();
      ctx.moveTo(cx + t, cy - 3);
      ctx.lineTo(cx + t, cy + 3);
      ctx.moveTo(cx - t, cy - 3);
      ctx.lineTo(cx - t, cy + 3);
      ctx.moveTo(cx - 3, cy + t);
      ctx.lineTo(cx + 3, cy + t);
      ctx.moveTo(cx - 3, cy - t);
      ctx.lineTo(cx + 3, cy - t);
      ctx.stroke();
    }

    // 肌色ライン (I 軸, 123°)
    const a = (123 * Math.PI) / 180;
    ctx.strokeStyle = "rgba(255,170,120,0.35)";
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(cx, cy);
    ctx.lineTo(cx + Math.cos(a) * rFull, cy - Math.sin(a) * rFull);
    ctx.stroke();
    ctx.setLineDash([]);

    // 75% / 100% カラーバーのターゲット
    const bars: [string, number, number, number][] = [
      ["R", 1, 0, 0],
      ["Mg", 1, 0, 1],
      ["B", 0, 0, 1],
      ["Cy", 0, 1, 1],
      ["G", 0, 1, 0],
      ["Yl", 1, 1, 0],
    ];
    for (const [name, r, g, b] of bars) {
      const [cb75, cr75] = cbcr(0.75 * r, 0.75 * g, 0.75 * b);
      const [x, y] = pos(cb75, cr75);
      const s = Math.max(6, R * 0.05);
      ctx.strokeStyle = "rgba(255,200,80,0.7)";
      ctx.strokeRect(x - s / 2, y - s / 2, s, s);
      const [cb1, cr1] = cbcr(r, g, b);
      const [x1, y1] = pos(cb1, cr1);
      ctx.strokeStyle = "rgba(255,200,80,0.4)";
      ctx.beginPath();
      ctx.arc(x1, y1, 2.5, 0, Math.PI * 2);
      ctx.stroke();
      // ラベルは 100% 点の外側
      const d = Math.hypot(x1 - cx, y1 - cy) || 1;
      ctx.fillStyle = "rgba(255,210,120,0.85)";
      ctx.fillText(name, x1 + ((x1 - cx) / d) * 11, y1 + ((y1 - cy) / d) * 11);
    }
    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255,255,255,0.45)";
    ctx.fillText(t("scopes.legend", "□75% ○100%"), 4, h - 9);
  }

  function drawGrids() {
    drawWaveGrid();
    drawVecGrid();
  }

  // 開いている間は、方式・モード・表示サイズが変わるたびに目盛りを描き直す
  $effect(() => {
    void standard;
    void mode;
    void locale();
    if (!open || !waveGrid || !vecGrid) return;
    drawGrids();
    const ro = new ResizeObserver(drawGrids);
    ro.observe(waveGrid);
    ro.observe(vecGrid);
    return () => ro.disconnect();
  });
</script>

<section class="scopes" class:open hidden={!open}>
  <header>
    {#if open}
      <select bind:value={mode} data-tip={t("scopes.mode.title", "波形の表示")}>
        <option value="luma">{t("scopes.luma", "輝度 (Y)")}</option>
        <option value="parade">{t("scopes.parade", "RGB パレード")}</option>
      </select>
      {#if mode === "parade"}
        <button class="parade-rgb" class:on={paradeRGB} onclick={() => (paradeRGB = !paradeRGB)} data-tip={t("scopes.paradeRGB.title", "パレードの線を R/G/B それぞれの色で描く")}>
          {t("scopes.paradeRGB", "RGB カラー")}
        </button>
      {/if}
      <label data-tip={t("scopes.persistence.title", "蛍光面の残光 (見た目の明るさが 1/10 に落ちるまでの時間)")}>
        {t("scopes.persistence", "残光")}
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
      <label data-tip={t("scopes.update.title", "表示を更新する速さ")}>
        {t("scopes.update", "更新")}
        <select bind:value={fps}>
          <option value={5}>5 fps</option>
          <option value={10}>10 fps</option>
          <option value={15}>15 fps</option>
          <option value={20}>20 fps</option>
          <option value={30}>30 fps</option>
          <option value={60}>60 fps</option>
        </select>
      </label>
      <label class="slider" data-tip={t("scopes.intensity.title", "ビームの明るさ (ダブルクリックで既定値)")}>
        {t("scopes.intensity", "輝度")}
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
      <label class="slider" data-tip={t("scopes.focus.title", "ビームの太さ (ダブルクリックで既定値)")}>
        {t("scopes.focus", "フォーカス")}
        <input
          type="range"
          min="0.5"
          max="4"
          step="0.05"
          bind:value={focus}
          ondblclick={() => (focus = 1.3)}
        />
      </label>
      <button class="bloom" class:on={bloom} onclick={() => (bloom = !bloom)} data-tip={t("scopes.bloom.title", "光のにじみ (ブルーム) を掛ける")}>
        {t("scopes.bloom", "ブルーム")}
      </button>
      <button onclick={clearScreen} data-tip={t("scopes.clear.title", "表示を消す")}>{t("scopes.clear", "消去")}</button>
    {/if}
  </header>
  {#if open}
    <div class="body">
      <div class="wave" style:--gutter="{GUTTER}px">
        <canvas class="data" bind:this={waveCanvas}></canvas>
        <canvas class="grid" bind:this={waveGrid}></canvas>
      </div>
      <div class="vec">
        <canvas class="data" bind:this={vecCanvas}></canvas>
        <canvas class="grid" bind:this={vecGrid}></canvas>
      </div>
      {#if glError}
        <p class="gl-error">{t("scopes.glError", "CRT シェーダーを初期化できません: {error}", { error: engineMessage(glError) })}</p>
      {/if}
    </div>
  {/if}
</section>

<style>
  .scopes {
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
  header label {
    display: flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .slider {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .slider input {
    width: 80px;
  }
  button.on {
    background: #ffd27a;
    color: #000;
  }
  .body {
    position: relative;
    display: flex;
    gap: 8px;
    height: 240px;
    padding: 0 8px 8px;
  }
  .gl-error {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    margin: 0;
    color: rgba(255, 255, 255, 0.6);
    font-size: 11px;
    pointer-events: none;
  }
  .wave,
  .vec {
    position: relative;
    background: #000;
    border: 1px solid var(--line);
    border-radius: 3px;
    overflow: hidden;
  }
  .wave {
    flex: 1;
    min-width: 0;
  }
  .vec {
    aspect-ratio: 1;
    height: 100%;
  }
  canvas {
    position: absolute;
    top: 0;
    height: 100%;
    display: block;
  }
  .wave .data {
    left: var(--gutter);
    width: calc(100% - var(--gutter));
  }
  .vec .data,
  .grid {
    left: 0;
    width: 100%;
  }
  .data {
    image-rendering: auto;
  }
  .grid {
    pointer-events: none;
  }
</style>
