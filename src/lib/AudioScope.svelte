<script lang="ts">
  // 音声のオシロスコープ。処理した音声 (モニター音量を掛ける前) を CRT のビームで描く。
  // 掃引はトリガの点から始め、掃引 1 回ごとに光を足す。X-Y 表示ではトリガを使わず、届いた音声を全部描く。
  // 開いている間だけエンジンに音声を溜めてもらう。
  import { invoke } from "@tauri-apps/api/core";
  import { onDestroy, untrack } from "svelte";
  import { CrtBeam, Phosphor } from "#lib/crtBeam.ts";
  import { engineMessage, locale, t } from "#lib/i18n.svelte.ts";

  let { open = false } = $props();

  // ---- 表示設定 (localStorage に保存) ----
  type View = "lr" | "overlay" | "xy";
  type Trigger = "l" | "r" | "off";
  const STORE_KEY = "vhs-audio-scope";
  const DEFAULTS = {
    view: "lr" as View,
    /** 画面の幅ぶんの時間 [ms] */
    span: 20,
    trigger: "l" as Trigger,
    gain: 1,
    /** 残光 [s] (見た目の明るさが 1/10 になるまで)。0 = なし、-1 = 無限 */
    persistence: 0.2,
    intensity: 1,
    focus: 1.3,
    bloom: false,
  };
  function load(): typeof DEFAULTS {
    try {
      return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(STORE_KEY) ?? "{}") };
    } catch {
      return DEFAULTS;
    }
  }
  const saved = load();
  let view = $state<View>(saved.view);
  let span = $state(saved.span);
  let trigger = $state<Trigger>(saved.trigger);
  let gain = $state(saved.gain);
  let persistence = $state(saved.persistence);
  let intensity = $state(saved.intensity);
  let focus = $state(saved.focus);
  let bloom = $state(saved.bloom === true);
  $effect(() => {
    const s = JSON.stringify({ view, span, trigger, gain, persistence, intensity, focus, bloom });
    try {
      localStorage.setItem(STORE_KEY, s);
    } catch {}
  });

  const FPS = 30;
  const GUTTER = 44;
  const FOOT = 18;
  /** 1 段の中で、振幅 1 の線の外に残す余白 */
  const MARGIN = 1.08;
  const COLORS: { beam: [number, number, number]; css: string }[] = [
    { beam: [0.35, 1.0, 0.45], css: "#7dff8f" },
    { beam: [1, 0.55, 0.1], css: "#ffb050" },
  ];

  let beamCanvas: HTMLCanvasElement | undefined = $state();
  let gridCanvas: HTMLCanvasElement | undefined = $state();
  let beam: CrtBeam | null = null;
  let glError = $state("");
  let hasSignal = $state(false);

  // ---- 受け取った音声 (左右交互)。buf の先頭は通算 bufStart フレーム目 ----
  let rate = 48000;
  let buf = new Float32Array(0);
  let bufStart = 0;
  /** 受け取り終えた通算フレーム */
  let received = 0;
  /** 次の掃引のトリガを探し始める通算フレーム */
  let next = 0;

  function take(ab: ArrayBuffer): number {
    const dv = new DataView(ab);
    const end = Number(dv.getBigUint64(0, true));
    rate = dv.getUint32(8, true);
    const fresh = new Float32Array(ab, 16);
    const n = fresh.length / 2;
    const start = end - n;
    if (start !== received || next < bufStart) {
      // 途切れた (開いた直後・描画が 1 秒以上止まった)
      buf = fresh;
      bufStart = start;
      next = start;
    } else if (n) {
      // もう使わない分を捨ててつなぐ
      const keep = buf.subarray(2 * (next - bufStart));
      const joined = new Float32Array(keep.length + fresh.length);
      joined.set(keep);
      joined.set(fresh, keep.length);
      buf = joined;
      bufStart = next;
    }
    received = end;
    return n;
  }

  /** `from` から `limit` フレームの中で、0 を下から上へ横切る所。雑音で何度も掛からないよう、振幅に応じて一度下がるのを待つ */
  function findTrigger(from: number, limit: number): number | null {
    const ch = trigger === "r" ? 1 : 0;
    const at = (i: number) => buf[2 * (i - bufStart) + ch];
    let peak = 0;
    for (let i = from; i < from + limit; i++) peak = Math.max(peak, Math.abs(at(i)));
    if (peak < 1e-4) return null;
    let armed = false;
    for (let i = from; i < from + limit; i++) {
      const v = at(i);
      if (v < -0.1 * peak) armed = true;
      else if (armed && v >= 0) return i;
    }
    return null;
  }

  // ---- ビームの線分を作る ----
  let segs = new Float32Array(5 * 16384);
  /** `count` フレームぶんの点を線分でつなぐ。戻り値は線分の数 */
  function polyline(count: number, energy: number, x: (i: number) => number, y: (i: number) => number): number {
    if (count * 5 > segs.length) segs = new Float32Array(count * 10);
    let px = x(0),
      py = y(0);
    for (let i = 1; i < count; i++) {
      const o = (i - 1) * 5;
      segs[o] = px;
      segs[o + 1] = py;
      segs[o + 2] = px = x(i);
      segs[o + 3] = py = y(i);
      segs[o + 4] = energy;
    }
    return Math.max(0, count - 1);
  }

  /** 1 段の中心と、振幅 1 の高さ [CSS px] */
  function lane(ch: number, h: number): { mid: number; amp: number } {
    const ph = h - FOOT;
    const rows = view === "lr" ? 2 : 1;
    const row = view === "lr" ? ch : 0;
    return { mid: ((row + 0.5) * ph) / rows, amp: ph / rows / 2 / MARGIN };
  }
  /** X-Y 表示の中心と、振幅 1 の長さ [CSS px] */
  const xyGeom = (w: number, h: number) => ({ cx: GUTTER + (w - GUTTER) / 2, cy: (h - FOOT) / 2, amp: (h - FOOT) / 2 / MARGIN });
  const clip = (v: number) => Math.max(-4, Math.min(4, v * gain));

  const phosphor = new Phosphor();
  function render(fresh: number) {
    if (!beam || !gridCanvas) return;
    if (beam.resize()) drawGrid();
    beam.sigma = focus;
    beam.bloom = bloom;
    const w = gridCanvas.clientWidth,
      h = gridCanvas.clientHeight;
    const sc = beam.scale;
    const pw = (w - GUTTER) * sc;

    // 描くもの: X-Y は届いた分を 1 本で、それ以外は掃引ごと
    const sweeps: { start: number; frames: number }[] = [];
    if (view === "xy") {
      if (fresh > 1) sweeps.push({ start: received - fresh, frames: fresh });
      next = received;
    } else {
      const frames = Math.max(2, Math.round((span / 1000) * rate));
      // トリガが掛からなければ、これだけ待って自走する (20 Hz の 1 周期)
      const wait = Math.round(0.05 * rate);
      // 描画が遅れたら古い分は飛ばす
      next = Math.max(next, received - frames - wait - Math.round(0.2 * rate));
      while (true) {
        const need = trigger === "off" ? 0 : wait;
        if (next + need + frames > received) break;
        const start = trigger === "off" ? next : (findTrigger(next, wait) ?? next);
        sweeps.push({ start, frames });
        next = start + frames;
      }
    }

    const drawn = persistence === 0 ? sweeps.slice(-1) : sweeps;
    // 長い掃引は更新の何回かに 1 度しか終わらないので、次の掃引が来るはずの時間までは暗くしない
    const { decay, gain: light } = phosphor.step(drawn.length > 0, persistence, beam.gamma, 0.25 + span / 1000);
    beam.fade(decay);
    for (const s of drawn) {
      const o = 2 * (s.start - bufStart);
      const energy = (intensity * light * pw) / drawn.length / s.frames;
      if (view === "xy") {
        const { cx, cy, amp } = xyGeom(w, h);
        beam.color = COLORS[0].beam;
        const n = polyline(
          s.frames,
          energy,
          (i) => (cx + clip(buf[o + 2 * i]) * amp) * sc,
          (i) => (cy - clip(buf[o + 2 * i + 1]) * amp) * sc,
        );
        beam.drawBeam(segs, n);
        continue;
      }
      for (let ch = 0; ch < 2; ch++) {
        const { mid, amp } = lane(ch, h);
        beam.color = COLORS[ch].beam;
        const n = polyline(
          s.frames,
          energy,
          (i) => GUTTER * sc + (i / (s.frames - 1)) * pw,
          (i) => (mid - clip(buf[o + 2 * i + ch]) * amp) * sc,
        );
        beam.drawBeam(segs, n);
      }
    }
    beam.present();
  }

  function clearScreen() {
    beam?.clear();
    beam?.present();
  }

  // ---- 取得と描画のループ ----
  let timer: ReturnType<typeof setTimeout> | null = null;
  async function tick() {
    const started = performance.now();
    try {
      const fresh = take(await invoke<ArrayBuffer>("get_audio_scope", { after: received }));
      if (fresh) hasSignal = true;
      render(fresh);
    } catch {
      // エンジンが止まっている間などは次で取り直す
    }
    if (timer !== null) timer = setTimeout(tick, Math.max(0, 1000 / FPS - (performance.now() - started)));
  }
  function stop() {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  }

  $effect(() => {
    if (!open) return;
    untrack(() => {
      invoke("set_audio_scope_active", { active: true }).catch(() => {});
      hasSignal = false;
      phosphor.reset();
      timer = setTimeout(tick, 0);
    });
    return () => {
      stop();
      invoke("set_audio_scope_active", { active: false }).catch(() => {});
    };
  });
  onDestroy(stop);

  $effect(() => {
    if (!open || !beamCanvas) return;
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

  // 軸の意味が変わったら蛍光面を消す
  $effect(() => {
    void view;
    void span;
    void gain;
    untrack(clearScreen);
  });

  // ---- 目盛り ----
  const fmt = (v: number) => String(Number(v.toPrecision(3)));
  function drawGrid() {
    const c = gridCanvas;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    const w = c.clientWidth,
      h = c.clientHeight;
    c.width = Math.max(1, Math.round(w * dpr));
    c.height = Math.max(1, Math.round(h * dpr));
    const ctx = c.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.font = "10px 'Segoe UI', sans-serif";
    ctx.lineWidth = 1;
    const line = (x0: number, y0: number, x1: number, y1: number, alpha: number) => {
      ctx.strokeStyle = `rgba(255,200,80,${alpha})`;
      ctx.beginPath();
      ctx.moveTo(Math.round(x0) + 0.5, Math.round(y0) + 0.5);
      ctx.lineTo(Math.round(x1) + 0.5, Math.round(y1) + 0.5);
      ctx.stroke();
    };
    const label = (s: string, x: number, y: number, align: CanvasTextAlign, color = "rgba(255,210,120,0.75)") => {
      ctx.textAlign = align;
      ctx.fillStyle = color;
      ctx.fillText(s, x, y);
    };
    ctx.textBaseline = "middle";
    const ph = h - FOOT;
    if (view === "xy") {
      const { cx, cy, amp } = xyGeom(w, h);
      for (const v of [-1, -0.5, 0, 0.5, 1]) {
        const a = v === 0 ? 0.45 : 0.2;
        line(cx + v * amp, cy - amp, cx + v * amp, cy + amp, a);
        line(cx - amp, cy - v * amp, cx + amp, cy - v * amp, a);
        label(fmt(v / gain), cx - amp - 6, cy - v * amp, "right");
        label(fmt(v / gain), cx + v * amp, h - 8, "center");
      }
      // 左右が同じ (モノラル) なら右上がりの斜めの線になる
      line(cx - amp, cy + amp, cx + amp, cy - amp, 0.12);
      label("L", cx + amp + 8, cy, "left");
      label("R", cx + 6, cy - amp + 8, "left");
      return;
    }
    for (let k = 0; k <= 10; k++) {
      const x = GUTTER + (k / 10) * (w - GUTTER);
      line(Math.min(x, w - 1), 0, Math.min(x, w - 1), ph, 0.13);
      label(fmt((k / 10) * span), k === 10 ? w - 4 : x, h - 8, k === 10 ? "right" : "center");
    }
    label("ms", 4, h - 8, "left", "rgba(255,255,255,0.45)");
    for (let ch = 0; ch < (view === "lr" ? 2 : 1); ch++) {
      const { mid, amp } = lane(ch, h);
      for (const v of [-1, -0.5, 0, 0.5, 1]) {
        line(GUTTER, mid - v * amp, w, mid - v * amp, v === 0 ? 0.45 : Math.abs(v) === 1 ? 0.28 : 0.13);
        label(fmt(v / gain), GUTTER - 6, mid - v * amp, "right");
      }
    }
    for (let ch = 0; ch < 2; ch++) {
      const y = view === "lr" ? lane(ch, h).mid - lane(ch, h).amp + 9 : 14 + ch * 13;
      label(ch ? "R" : "L", GUTTER + 6, y, "left", COLORS[ch].css);
    }
  }

  $effect(() => {
    void view;
    void span;
    void gain;
    void locale();
    if (!open || !gridCanvas) return;
    drawGrid();
    const ro = new ResizeObserver(drawGrid);
    ro.observe(gridCanvas);
    return () => ro.disconnect();
  });
</script>

<section class="ascope" hidden={!open}>
  {#if open}
    <header>
      <span class="seg" role="group" aria-label={t("ascope.view", "表示")}>
        <button class:on={view === "lr"} onclick={() => (view = "lr")} data-tip={t("ascope.lr.title", "左を上、右を下に並べる")}>{t("ascope.lr", "L / R")}</button>
        <button class:on={view === "overlay"} onclick={() => (view = "overlay")} data-tip={t("ascope.overlay.title", "左右を色分けして重ねる")}>{t("ascope.overlay", "重ねる")}</button>
        <button class:on={view === "xy"} onclick={() => (view = "xy")} data-tip={t("ascope.xy.title", "横軸を左、縦軸を右にしたリサージュ図形")}>X-Y</button>
      </span>
      {#if view !== "xy"}
        <label data-tip={t("ascope.span.title", "画面の幅ぶんの時間")}>
          {t("ascope.span", "時間")}
          <select bind:value={span}>
            {#each [2, 5, 10, 20, 50, 100, 200] as ms (ms)}<option value={ms}>{ms} ms</option>{/each}
          </select>
        </label>
        <label data-tip={t("ascope.trigger.title", "信号が 0 を下から上へ横切る所から掃引を始める (掛からなければ自走)")}>
          {t("ascope.trigger", "トリガ")}
          <select bind:value={trigger}>
            <option value="l">L</option>
            <option value="r">R</option>
            <option value="off">{t("ascope.trigger.off", "なし")}</option>
          </select>
        </label>
      {/if}
      <label data-tip={t("ascope.gain.title", "縦の拡大")}>
        {t("ascope.gain", "倍率")}
        <select bind:value={gain}>
          {#each [1, 2, 4, 8, 16, 32] as g (g)}<option value={g}>×{g}</option>{/each}
        </select>
      </label>
      <label data-tip={t("osc.persistence.title", "蛍光面の残光 (見た目の明るさが 1/10 に落ちるまでの時間)")}>
        {t("osc.persistence", "残光")}
        <select bind:value={persistence}>
          <option value={0}>{t("osc.none", "なし")}</option>
          {#each [0.05, 0.2, 0.5, 1, 3] as s (s)}<option value={s}>{s} s</option>{/each}
          <option value={-1}>{t("osc.infinite", "無限")}</option>
        </select>
      </label>
      <label data-tip={t("osc.intensity.title", "ビームの明るさ (ダブルクリックで既定値)")}>
        {t("osc.intensity", "輝度")}
        <input
          type="range"
          min="-3"
          max="3"
          step="0.05"
          value={Math.log2(intensity)}
          oninput={(e) => (intensity = 2 ** Number(e.currentTarget.value))}
          ondblclick={() => (intensity = 1)}
        />
      </label>
      <label data-tip={t("osc.focus.title", "ビームの太さ (ダブルクリックで既定値)")}>
        {t("osc.focus", "フォーカス")}
        <input type="range" min="0.5" max="4" step="0.05" bind:value={focus} ondblclick={() => (focus = 1.3)} />
      </label>
      <button class:on={bloom} onclick={() => (bloom = !bloom)} data-tip={t("osc.bloom.title", "光のにじみ (ブルーム) を掛ける")}>{t("osc.bloom", "ブルーム")}</button>
      <button onclick={clearScreen} data-tip={t("osc.clear.title", "表示を消す")}>{t("osc.clear", "消去")}</button>
    </header>
    <div class="screen">
      <canvas bind:this={gridCanvas}></canvas>
      <canvas class="beam" bind:this={beamCanvas}></canvas>
      {#if glError}
        <div class="wait">{t("osc.beamError", "ビームを描けません: {error}", { error: engineMessage(glError) })}</div>
      {:else if !hasSignal}
        <div class="wait">{t("ascope.waiting", "音声を待っています… (ファイルの再生か音声の取り込みの間だけ表示)")}</div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .ascope {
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
  label input {
    width: 80px;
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
  button.on {
    background: #ffd27a;
    color: #000;
  }
  .screen {
    position: relative;
    height: 260px;
    margin: 0 8px 8px;
    background: #000;
    border: 1px solid var(--line);
    border-radius: 3px;
    overflow: hidden;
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
  .wait {
    position: absolute;
    top: 8px;
    left: 70px;
    color: rgba(255, 255, 255, 0.6);
    font-size: 11px;
    pointer-events: none;
  }
</style>
