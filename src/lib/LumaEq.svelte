<script lang="ts">
  // 再生輝度のパラメトリック EQ。グラフの点をドラッグして周波数と利得を決め、Q と種類は下の欄で変える。
  // 線は実際に掛かる特性 (全バンドと「再生ピーキング」の合計)、塗りは選択中のバンドだけの特性。
  import { numeric } from "#lib/numeric.ts";
  import { t } from "#lib/i18n.svelte.ts";
  import { bandDb, sharpnessDb, SAMPLE_RATE_MHZ, type EqBand, type EqKind } from "#lib/lumaEq.ts";
  import type { Standard } from "#lib/params.ts";

  let {
    bands,
    defaults,
    standard,
    sharpness,
    disabled = false,
    onchange,
  }: {
    bands: EqBand[];
    defaults: EqBand[] | undefined;
    standard: Standard;
    /** 「再生ピーキング」の利得 [dB]。EQ が無効でも掛かる */
    sharpness: number;
    disabled?: boolean;
    onchange: (index: number, key: keyof EqBand, value: number | EqKind) => void;
  } = $props();

  const H = 150;
  const PAD = { l: 26, r: 8, t: 8, b: 18 };
  const F_MIN = 0.1;
  const F_MAX = 5;
  const DB_MAX = 15;
  const GAIN_MAX = 12;
  const Q_MIN = 0.3;
  const Q_MAX = 6;
  const FREQ_TICKS = [0.1, 0.2, 0.5, 1, 2, 5];
  const DB_TICKS = [-12, -6, 0, 6, 12];

  let width = $state(300);
  let selected = $state(1);
  let dragging = $state(false);
  let svg: SVGSVGElement | undefined = $state();

  const fs = $derived(SAMPLE_RATE_MHZ[standard]);
  const plotW = $derived(Math.max(20, width - PAD.l - PAD.r));
  const plotH = H - PAD.t - PAD.b;
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
  const X = (f: number) => PAD.l + (Math.log(clamp(f, F_MIN, F_MAX) / F_MIN) / Math.log(F_MAX / F_MIN)) * plotW;
  const Y = (db: number) => PAD.t + ((DB_MAX - clamp(db, -DB_MAX, DB_MAX)) / (2 * DB_MAX)) * plotH;
  const freqAt = (x: number) => F_MIN * (F_MAX / F_MIN) ** ((x - PAD.l) / plotW);
  const gainAt = (y: number) => DB_MAX - ((y - PAD.t) / plotH) * 2 * DB_MAX;
  const round = (v: number, step: number) => Number((Math.round(v / step) * step).toFixed(3));

  function curve(gain: (f: number) => number): string {
    const n = Math.max(40, Math.round(plotW / 2));
    let d = "";
    for (let i = 0; i <= n; i++) {
      const x = PAD.l + (plotW * i) / n;
      d += `${i ? "L" : "M"}${x.toFixed(1)} ${Y(gain(freqAt(x))).toFixed(1)}`;
    }
    return d;
  }

  const band = $derived(bands[selected]);
  const total = $derived(
    curve((f) => (disabled ? 0 : bands.reduce((sum, b) => sum + bandDb(b, f, fs), 0)) + sharpnessDb(sharpness, f, fs)),
  );
  const single = $derived(`${curve((f) => bandDb(band, f, fs))}L${PAD.l + plotW} ${Y(0)}L${PAD.l} ${Y(0)}Z`);

  const bandName = (i: number) => t("eq.band", "バンド {n}", { n: i + 1 });
  const describe = (b: EqBand) => `${b.freq_mhz.toFixed(2)} MHz, ${b.gain_db.toFixed(1)} dB, Q ${b.q.toFixed(2)}`;

  function move(i: number, freq: number, gain: number) {
    onchange(i, "freq_mhz", round(clamp(freq, F_MIN, F_MAX), 0.01));
    onchange(i, "gain_db", round(clamp(gain, -GAIN_MAX, GAIN_MAX), 0.1));
  }

  function onDown(e: PointerEvent, i: number) {
    selected = i;
    if (disabled || e.button !== 0) return;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    dragging = true;
  }
  function onMove(e: PointerEvent, i: number) {
    if (!dragging || disabled || !svg) return;
    const box = svg.getBoundingClientRect();
    move(i, freqAt(e.clientX - box.left), gainAt(e.clientY - box.top));
  }

  /** 矢印: 周波数・利得、PageUp / PageDown: Q。Shift で細かく動かす */
  function onKey(e: KeyboardEvent, i: number) {
    if (disabled) return;
    const b = bands[i];
    const fine = e.shiftKey;
    const df = fine ? 1.01 : 1.06;
    const dg = fine ? 0.1 : 0.5;
    const dq = fine ? 1.03 : 1.15;
    // 低い周波数でも必ず 1 刻みは動かす
    const up = Math.max(b.freq_mhz * df, b.freq_mhz + 0.01);
    const down = Math.min(b.freq_mhz / df, b.freq_mhz - 0.01);
    if (e.key === "ArrowRight") move(i, up, b.gain_db);
    else if (e.key === "ArrowLeft") move(i, down, b.gain_db);
    else if (e.key === "ArrowUp") move(i, b.freq_mhz, b.gain_db + dg);
    else if (e.key === "ArrowDown") move(i, b.freq_mhz, b.gain_db - dg);
    else if (e.key === "PageUp") onchange(i, "q", round(clamp(b.q * dq, Q_MIN, Q_MAX), 0.01));
    else if (e.key === "PageDown") onchange(i, "q", round(clamp(b.q / dq, Q_MIN, Q_MAX), 0.01));
    else return;
    e.preventDefault();
  }

  function reset(i: number, keys: (keyof EqBand)[] = ["kind", "freq_mhz", "gain_db", "q"]) {
    const d = defaults?.[i];
    if (d && !disabled) for (const k of keys) onchange(i, k, d[k]);
  }

  const sliders = $derived([
    { key: "freq_mhz" as const, label: t("eq.freq", "周波数"), min: F_MIN, max: F_MAX, step: 0.01, digits: 2, unit: " MHz" },
    { key: "gain_db" as const, label: t("eq.gain", "利得"), min: -GAIN_MAX, max: GAIN_MAX, step: 0.1, digits: 1, unit: " dB" },
    { key: "q" as const, label: t("eq.q", "Q (鋭さ)"), min: Q_MIN, max: Q_MAX, step: 0.01, digits: 2, unit: "" },
  ]);
</script>

<div class="eq" class:off={disabled} bind:clientWidth={width}>
  <svg bind:this={svg} {width} height={H} role="group" aria-label={t("eq.graph", "再生 EQ の周波数特性")}>
    {#each DB_TICKS as db (db)}
      <line class="grid" class:zero={db === 0} x1={PAD.l} x2={PAD.l + plotW} y1={Y(db)} y2={Y(db)} />
      <text x={PAD.l - 4} y={Y(db)} text-anchor="end" dominant-baseline="middle">{db}</text>
    {/each}
    <text x={PAD.l + 4} y={PAD.t + 10}>dB</text>
    {#each FREQ_TICKS as f (f)}
      <line class="grid" x1={X(f)} x2={X(f)} y1={PAD.t} y2={PAD.t + plotH} />
      <text x={X(f)} y={H - 5} text-anchor={f === F_MAX ? "end" : "middle"}>{f === F_MAX ? `${f} MHz` : f}</text>
    {/each}
    {#if !disabled}<path class="single" d={single} />{/if}
    <path class="total" d={total} />
    {#each bands as b, i (i)}
      <g
        class="handle"
        class:selected={i === selected}
        transform={`translate(${X(b.freq_mhz)} ${Y(b.gain_db)})`}
        role="slider"
        tabindex={disabled ? -1 : 0}
        aria-disabled={disabled}
        aria-label={bandName(i)}
        aria-valuemin={-GAIN_MAX}
        aria-valuemax={GAIN_MAX}
        aria-valuenow={b.gain_db}
        aria-valuetext={describe(b)}
        onpointerdown={(e) => onDown(e, i)}
        onpointermove={(e) => onMove(e, i)}
        onpointerup={() => (dragging = false)}
        onpointercancel={() => (dragging = false)}
        onfocus={() => (selected = i)}
        onkeydown={(e) => onKey(e, i)}
        ondblclick={() => reset(i)}
      >
        <circle class="hit" r="13" />
        <circle class="dot" r="8" />
        <text text-anchor="middle" dominant-baseline="central">{i + 1}</text>
      </g>
    {/each}
  </svg>

  <div class="bar">
    <div class="tabs" role="group" aria-label={t("eq.bands", "バンド")}>
      {#each bands as _, i (i)}
        <button class:on={i === selected} aria-pressed={i === selected} aria-label={bandName(i)} {disabled} onclick={() => (selected = i)}>{i + 1}</button>
      {/each}
    </div>
    <select
      aria-label={t("eq.kind", "種類")}
      {disabled}
      value={band.kind}
      onchange={(e) => onchange(selected, "kind", (e.target as HTMLSelectElement).value as EqKind)}
    >
      <option value="peaking">{t("eq.kind.peaking", "ピーキング")}</option>
      <option value="low_shelf">{t("eq.kind.low_shelf", "ローシェルフ")}</option>
      <option value="high_shelf">{t("eq.kind.high_shelf", "ハイシェルフ")}</option>
    </select>
    <button {disabled} onclick={() => bands.forEach((_, i) => reset(i))}>{t("eq.reset", "すべて戻す")}</button>
  </div>

  {#each sliders as s (s.key)}
    <label class="slider">
      <span class="name">{s.label}</span>
      <input
        type="range"
        use:numeric
        {disabled}
        min={s.min}
        max={s.max}
        step={s.step}
        value={band[s.key]}
        oninput={(e) => onchange(selected, s.key, Number((e.target as HTMLInputElement).value))}
        ondblclick={() => reset(selected, [s.key])}
      />
      <span class="val">{band[s.key].toFixed(s.digits)}{s.unit}</span>
    </label>
  {/each}
</div>

<style>
  .eq {
    padding: 2px 0 4px;
  }
  svg {
    display: block;
    background: #0c0d10;
    border-radius: 3px;
  }
  .grid {
    stroke: rgba(255, 255, 255, 0.07);
  }
  .grid.zero {
    stroke: rgba(255, 255, 255, 0.25);
  }
  svg text {
    fill: rgba(255, 255, 255, 0.5);
    font-size: 10px;
  }
  .total {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
  }
  .single {
    fill: var(--accent);
    opacity: 0.18;
  }
  .handle {
    cursor: grab;
    outline: none;
    touch-action: none;
  }
  .handle:active {
    cursor: grabbing;
  }
  .handle .hit {
    fill: transparent;
  }
  .handle .dot {
    fill: #2a2d36;
    stroke: var(--muted);
  }
  .handle text {
    fill: var(--text);
    pointer-events: none;
    user-select: none;
  }
  .handle.selected .dot {
    fill: var(--accent);
    stroke: var(--accent);
  }
  .handle.selected text {
    fill: #0c0d10;
    font-weight: 700;
  }
  .handle:focus-visible .dot {
    stroke: #fff;
    stroke-width: 2;
  }
  .off .handle {
    cursor: default;
    opacity: 0.4;
  }
  .off .total {
    stroke: var(--muted);
  }
  .bar {
    display: flex;
    gap: 6px;
    margin: 6px 0 2px;
  }
  .bar select {
    flex: 1;
    min-width: 0;
  }
  .tabs {
    display: flex;
    gap: 2px;
  }
  .tabs .on {
    border-color: var(--accent);
    color: var(--accent);
  }
  .slider {
    display: grid;
    grid-template-columns: 118px 1fr 78px;
    align-items: center;
    gap: 6px;
    padding: 2px 0;
  }
  .slider input {
    width: 100%;
  }
  .name {
    color: var(--muted);
  }
  .val {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .off .name,
  .off .val {
    color: #5a5e69;
  }
</style>
