<script lang="ts">
  // パフォーマンスの時系列 (直近 60 秒)。区間ごとの処理時間を積み上げ面で描く。
  // 値はステータスバーと同じサンプルを、グラフメニューで選んだ間隔で受け取る。
  import { untrack } from "svelte";
  import { locale, t } from "#lib/i18n.svelte.ts";
  import { PERF_COLORS, PERF_KEYS, PERF_WINDOW_MS, type PerfKey, type PerfSample } from "#lib/perf.ts";

  let {
    samples,
    budget,
    labels,
    open = false,
  }: { samples: PerfSample[]; budget: number; labels: Record<PerfKey, string>; open?: boolean } = $props();

  const PAD = { l: 46, r: 10, t: 10, b: 18 };
  let canvas: HTMLCanvasElement | undefined = $state();
  /** カーソル位置に対応する時刻 [performance.now]。null なら最新を表示 */
  let hoverT: number | null = $state(null);

  /** 表示中のサンプルのうち、t に一番近いもの */
  function nearest(t: number): number {
    let best = -1;
    let bestD = Infinity;
    for (let i = 0; i < samples.length; i++) {
      const d = Math.abs(samples[i].t - t);
      if (d < bestD) {
        bestD = d;
        best = i;
      }
    }
    return best;
  }

  const latest = $derived(samples.length ? samples[samples.length - 1] : null);
  const hover = $derived.by(() => {
    if (hoverT == null || !samples.length) return null;
    const i = nearest(hoverT);
    return i >= 0 ? samples[i] : null;
  });
  const shown = $derived(hover ?? latest);
  const total = $derived(shown ? shown.ms.reduce((sum, ms) => sum + ms, 0) : 0);

  const fmt = (ms: number) => ms.toFixed(ms >= 100 ? 0 : ms >= 10 ? 1 : 2);

  function draw() {
    const el = canvas;
    if (!el) return;
    const dpr = window.devicePixelRatio || 1;
    const w = el.clientWidth;
    const h = el.clientHeight;
    if (w <= 0 || h <= 0) return;
    const pw = Math.round(w * dpr);
    const ph = Math.round(h * dpr);
    if (el.width !== pw || el.height !== ph) {
      el.width = pw;
      el.height = ph;
    }
    const ctx = el.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const x0 = PAD.l;
    const x1 = w - PAD.r;
    const y0 = PAD.t;
    const y1 = h - PAD.b;
    const plotW = x1 - x0;
    const plotH = y1 - y0;
    if (plotW <= 4 || plotH <= 4) return;

    const n = samples.length;
    const endT = n ? samples[n - 1].t : performance.now();
    const startT = endT - PERF_WINDOW_MS;

    // 縦軸の上限は予算と実測の大きい方 (超えた分も見えるようにする)
    let top = budget;
    for (let i = 0; i < n; i++) {
      const s = samples[i];
      if (s.t < startT) continue;
      let sum = 0;
      for (let k = 0; k < s.ms.length; k++) sum += s.ms[k];
      if (sum > top) top = sum;
    }
    const yMax = Math.max(1, top * 1.08);
    const X = (tt: number) => x0 + ((tt - startT) / PERF_WINDOW_MS) * plotW;
    const Y = (ms: number) => y1 - (Math.min(ms, yMax) / yMax) * plotH;

    // 目盛り (横: ms、縦: 秒)
    ctx.font = "10px 'Segoe UI', sans-serif";
    ctx.lineWidth = 1;
    const rows = 4;
    ctx.textAlign = "right";
    ctx.textBaseline = "middle";
    for (let i = 0; i <= rows; i++) {
      const v = (yMax * i) / rows;
      const y = Math.round(Y(v)) + 0.5;
      ctx.strokeStyle = i === 0 ? "rgba(255,255,255,0.22)" : "rgba(255,255,255,0.07)";
      ctx.beginPath();
      ctx.moveTo(x0, y);
      ctx.lineTo(x1, y);
      ctx.stroke();
      ctx.fillStyle = "rgba(255,255,255,0.42)";
      ctx.fillText(fmt(v), x0 - 5, y);
    }
    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255,255,255,0.42)";
    ctx.fillText("ms", 4, y0 + 5);

    const span = PERF_WINDOW_MS / 1000;
    ctx.textBaseline = "top";
    for (let sec = span; sec >= 0; sec -= 15) {
      const x = Math.round(X(endT - sec * 1000)) + 0.5;
      if (sec !== 0) {
        ctx.strokeStyle = "rgba(255,255,255,0.05)";
        ctx.beginPath();
        ctx.moveTo(x, y0);
        ctx.lineTo(x, y1);
        ctx.stroke();
      }
      ctx.fillStyle = "rgba(255,255,255,0.42)";
      ctx.textAlign = sec === 0 ? "right" : sec === span ? "left" : "center";
      ctx.fillText(sec === 0 ? t("perf.history.now", "現在") : `-${sec}s`, x + (sec === 0 ? -3 : sec === span ? 3 : 0), y1 + 4);
    }

    // 区間ごとの積み上げ面
    let first = 0;
    while (first < n && samples[first].t < startT) first++;
    if (n > first) {
      for (let k = 0; k < PERF_KEYS.length; k++) {
        const color = PERF_COLORS[PERF_KEYS[k]];
        // 上端を左→右、下端を右→左にたどって閉じる
        ctx.beginPath();
        for (let i = first; i < n; i++) {
          const ms = samples[i].ms;
          let lo = 0;
          for (let j = 0; j < k; j++) lo += ms[j];
          const x = X(samples[i].t);
          const y = Y(lo + (ms[k] ?? 0));
          if (i === first) ctx.moveTo(x, y);
          else ctx.lineTo(x, y);
        }
        for (let i = n - 1; i >= first; i--) {
          const ms = samples[i].ms;
          let lo = 0;
          for (let j = 0; j < k; j++) lo += ms[j];
          ctx.lineTo(X(samples[i].t), Y(lo));
        }
        ctx.closePath();
        ctx.fillStyle = `${color}b3`;
        ctx.fill();

        ctx.beginPath();
        for (let i = first; i < n; i++) {
          const ms = samples[i].ms;
          let lo = 0;
          for (let j = 0; j < k; j++) lo += ms[j];
          const x = X(samples[i].t);
          const y = Y(lo + (ms[k] ?? 0));
          if (i === first) ctx.moveTo(x, y);
          else ctx.lineTo(x, y);
        }
        ctx.strokeStyle = color;
        ctx.globalAlpha = 0.9;
        ctx.stroke();
        ctx.globalAlpha = 1;
      }
    }

    // 1 フィールドの上限
    const by = Math.round(Y(budget)) + 0.5;
    ctx.strokeStyle = "rgba(255,90,90,0.8)";
    ctx.setLineDash([5, 4]);
    ctx.beginPath();
    ctx.moveTo(x0, by);
    ctx.lineTo(x1, by);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.fillStyle = "rgba(255,130,130,0.9)";
    ctx.textAlign = "left";
    ctx.textBaseline = "bottom";
    ctx.fillText(t("perf.history.budget", "上限 {ms} ms", { ms: fmt(budget) }), x0 + 3, by - 2);

    if (!n) {
      ctx.fillStyle = "rgba(255,255,255,0.5)";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(t("perf.history.empty", "データを収集中…"), x0 + plotW / 2, y0 + plotH / 2);
    }

    if (hoverT != null) {
      const i = nearest(hoverT);
      if (i >= 0 && samples[i].t >= startT) {
        const x = Math.round(X(samples[i].t)) + 0.5;
        ctx.strokeStyle = "rgba(255,255,255,0.45)";
        ctx.setLineDash([3, 3]);
        ctx.beginPath();
        ctx.moveTo(x, y0);
        ctx.lineTo(x, y1);
        ctx.stroke();
        ctx.setLineDash([]);
      }
    }
  }

  // 開いている間だけ描く。表示サイズが変わったら描き直す
  $effect(() => {
    if (!open || !canvas) return;
    untrack(draw);
    const ro = new ResizeObserver(() => draw());
    ro.observe(canvas);
    return () => ro.disconnect();
  });

  // サンプル・予算・表示言語・カーソルが変わったら描き直す
  $effect(() => {
    void samples;
    void budget;
    void hoverT;
    void open;
    void locale();
    if (open) draw();
  });

  function onMove(e: PointerEvent) {
    if (!canvas || !samples.length) return;
    const r = canvas.getBoundingClientRect();
    const x = e.clientX - r.left;
    if (x < PAD.l || x > r.width - PAD.r) {
      hoverT = null;
      return;
    }
    const endT = samples[samples.length - 1].t;
    hoverT = endT - PERF_WINDOW_MS + ((x - PAD.l) / (r.width - PAD.l - PAD.r)) * PERF_WINDOW_MS;
  }
</script>

<section class="perf-hist" hidden={!open}>
  {#if open}
    <header>
      <strong>{t("perf.history.title", "パフォーマンスの推移")}</strong>
      <span class="total" class:over={total > budget}>
        {t("perf.history.total", "合計 {ms} ms", { ms: fmt(total) })} / {fmt(budget)} ms
      </span>
      {#if hover && latest && hover !== latest}
        <span>{t("perf.history.ago", "{s} 秒前", { s: ((latest.t - hover.t) / 1000).toFixed(1) })}</span>
      {/if}
      <span class="window">{t("perf.history.window", "直近 {s} 秒", { s: PERF_WINDOW_MS / 1000 })}</span>
    </header>
    <div class="legend">
      {#each PERF_KEYS as key, i (key)}
        <span class="chip" data-tip={labels[key] ?? key}>
          <i style:background={PERF_COLORS[key]}></i>
          {labels[key] ?? key}
          <b>{fmt(shown?.ms[i] ?? 0)}</b>
        </span>
      {/each}
    </div>
    <div class="plot">
      <canvas
        bind:this={canvas}
        aria-label={t("perf.history.aria", "処理時間の推移 (直近 60 秒)")}
        onpointermove={onMove}
        onpointerleave={() => (hoverT = null)}
      ></canvas>
    </div>
  {/if}
</section>

<style>
  .perf-hist {
    border-top: 1px solid var(--line);
    background: #0c0d10;
    padding: 6px 8px 8px;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 12px;
    color: var(--muted);
    font-size: 11.5px;
  }
  header strong {
    color: var(--text);
    font-size: 12px;
  }
  .total {
    font-variant-numeric: tabular-nums;
  }
  .total.over {
    color: var(--danger);
  }
  .window {
    margin-left: auto;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 14px;
    padding: 4px 0 6px;
    color: var(--muted);
    font-size: 11.5px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .chip i {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .chip b {
    color: var(--text);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .plot {
    height: 200px;
    background: #000;
    border: 1px solid var(--line);
    border-radius: 3px;
    overflow: hidden;
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    cursor: crosshair;
  }
</style>
