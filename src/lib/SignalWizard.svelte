<script lang="ts">
  // 取り込んだ信号のファイルの読み方を決めて開く。種類 → 読み方 → 確認の 3 段で、右の試し読みにすぐ反映する。
  import { invoke } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount, untrack } from "svelte";
  import { engineMessage, t } from "#lib/i18n.svelte.ts";
  import type { Standard } from "#lib/params.ts";
  import { parsePreview, SIGNAL_EXTS, type FileInfo, type Medium, type Preview, type SampleFormat, type SignalKind, type SignalSpec } from "#lib/signal.ts";

  let {
    path,
    tape,
    onpick,
    onclose,
  }: {
    path: string;
    /** いま選んでいるテープのフォーマットの名前。信号のままでは記録できないフォーマットなら null */
    tape: string | null;
    /** 別のファイルを選んだ */
    onpick: (path: string) => void;
    onclose: () => void;
  } = $props();

  const file = untrack(() => path);
  const name = file.replace(/^.*[\\/]/, "");

  let root: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let step = $state(0);
  let info = $state.raw<FileInfo | null>(null);
  let spec = $state<SignalSpec | null>(null);
  let media = $state.raw<Medium[]>([]);
  let failure = $state("");
  let opening = $state(false);

  // ---- 自動判別 ----
  let guess = $state<"idle" | "busy" | "found" | "none">("idle");
  /** 判別を始めた後に手で変えたか (変えていたら、結果で上書きしない) */
  let touched = false;
  async function detect() {
    guess = "busy";
    touched = false;
    try {
      const g = await invoke<{ spec: SignalSpec; score: number } | null>("signal_guess", { path: file });
      if (touched) guess = "idle";
      else if (g) {
        spec = { ...g.spec, through_tape: spec?.through_tape ?? false };
        guess = "found";
      } else guess = "none";
    } catch (e) {
      guess = "none";
      failure = engineMessage(String(e));
    }
  }

  onMount(() => {
    root.focus();
    (async () => {
      try {
        [media, info] = await Promise.all([invoke<Medium[]>("signal_media"), invoke<FileInfo>("signal_inspect", { path: file })]);
        spec = info.spec;
        if (info.spec.kind !== "tbc") await detect();
      } catch (e) {
        failure = engineMessage(String(e));
      }
    })();
  });

  // ---- 試し読み ----
  let seconds = $state(0);
  let shown = $state.raw<Preview | null>(null);
  let trouble = $state("");
  let reading = $state(false);
  const length = $derived(shown?.duration ?? 0);
  const request = $derived(spec && guess !== "busy" ? JSON.stringify([$state.snapshot(spec), seconds]) : null);
  let busy = false;
  let wanted: string | null = null;
  async function refresh() {
    if (busy) return;
    busy = reading = true;
    while (wanted) {
      const [s, at] = JSON.parse(wanted);
      wanted = null;
      try {
        const { info, image } = parsePreview(await invoke<ArrayBuffer>("signal_preview", { spec: s, seconds: at }));
        shown = info;
        trouble = "";
        if (canvas) {
          [canvas.width, canvas.height] = [image.width, image.height];
          canvas.getContext("2d")!.putImageData(image, 0, 0);
        }
      } catch (e) {
        trouble = engineMessage(String(e));
      }
    }
    busy = reading = false;
  }
  $effect(() => {
    if (!request) return;
    const timer = setTimeout(() => {
      wanted = request;
      refresh();
    }, 200);
    return () => clearTimeout(timer);
  });

  const quality = $derived(shown?.quality);
  const locked = $derived(!!quality && quality.lines > 0.8);
  /** 測ったライン周期から求めた標本化周波数が、指定と違う */
  const rateOff = $derived(
    !!spec && spec.kind !== "tbc" && !!quality && quality.lines > 0.5 && quality.measured_rate > 0 && Math.abs(quality.measured_rate / spec.sample_rate - 1) > 0.002,
  );
  const verdict = $derived.by(() => {
    if (!quality || !spec) return "";
    if (!locked) return t("signal.noSync", "同期が見つかりません。信号の種類・方式・標本化周波数を確かめてください");
    if (!quality.vsync) return t("signal.noVsync", "垂直同期がないので、画面の上下の位置は決まりません");
    if (quality.burst < 0.5) return t("signal.noBurst", "色のバーストがそろわないので、白黒になるか色が乱れます");
    if (shown && shown.ms > shown.budget) return t("signal.slow", "この PC では実時間に間に合わず、ゆっくり再生されます。書き出しには影響しません");
    return "";
  });

  // ---- 読み方 ----
  const MEDIA: Record<string, string> = $derived({
    vhs: "VHS",
    svhs: "S-VHS",
    beta: t("signal.medium.beta", "ベータ"),
    video8: t("signal.medium.video8", "8 ミリビデオ"),
    hi8: "Hi8",
    ld: "LaserDisc",
  });
  const same = (a: object, b: object) => JSON.stringify(a) === JSON.stringify(b);
  let mediumId = $state("vhs");
  const medium = $derived(spec && media.find((m) => m.standard === spec!.standard && same(m.rf, spec!.rf))?.id);
  $effect(() => {
    if (medium) mediumId = medium;
  });
  function edit(change: (s: SignalSpec) => void) {
    if (!spec) return;
    touched = true;
    if (guess === "found") guess = "idle";
    change(spec);
  }
  function setMedium(id: string, standard?: Standard) {
    edit((s) => {
      if (standard) s.standard = standard;
      const rf = media.find((m) => m.id === id && m.standard === s.standard)?.rf;
      if (rf) s.rf = { ...rf };
    });
  }
  function setKind(kind: SignalKind) {
    edit((s) => (s.kind = kind));
  }
  function setLevels(mode: string) {
    // RARVS の書き出しと同じ範囲から始める
    const lo = spec?.standard === "pal" ? -47.86 : -45;
    edit((s) => (s.levels = mode === "fixed" ? { mode: "fixed", lo, hi: 135 } : { mode: "auto" }));
  }
  const number = (e: Event, set: (s: SignalSpec, v: number) => void) => {
    const v = Number((e.target as HTMLInputElement).value);
    if (Number.isFinite(v)) edit((s) => set(s, v));
  };
  const RATES = [28.636363, 40, 14.318182, 35.46895, 17.734475, 28.8, 20, 16];
  const mhz = (hz: number) => String(Number((hz / 1e6).toFixed(6)));
  const FORMATS: [SampleFormat, string][] = $derived([
    ["s8", t("signal.format.s8", "符号付き 8 bit")],
    ["u8", t("signal.format.u8", "符号なし 8 bit")],
    ["s16", t("signal.format.s16", "符号付き 16 bit")],
    ["u16", t("signal.format.u16", "符号なし 16 bit")],
    ["packed10", t("signal.format.packed10", "10 bit 詰め (.lds)")],
  ]);
  const KINDS: [SignalKind, string, string][] = $derived([
    ["composite", t("signal.kind.composite", "コンポジット映像"), t("signal.kind.composite.note", "映像端子の信号を取り込んだもの。RARVS が書き出した raw もこれ")],
    ["rf", t("signal.kind.rf", "ヘッド・ピックアップの RF"), t("signal.kind.rf.note", "ビデオテープや LaserDisc の FM の信号を、復調の前で取り込んだもの")],
    ["tbc", t("signal.kind.tbc", "復号済みの TBC"), t("signal.kind.tbc.note", "ld-decode・vhs-decode が書き出した .tbc")],
  ]);
  const STEPS = $derived([t("signal.step.kind", "信号の種類"), t("signal.step.format", "読み方"), t("signal.step.check", "確認")]);
  const kindName = $derived(spec ? (spec.kind === "rf" ? `${MEDIA[mediumId]} RF` : KINDS.find((k) => k[0] === spec!.kind)![1]) : "");
  const size = $derived(info ? (info.bytes >= 1e9 ? `${(info.bytes / 1e9).toFixed(2)} GB` : `${(info.bytes / 1e6).toFixed(1)} MB`) : "");
  const time = (s: number) => `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, "0")}`;

  async function pick() {
    const p = await open({ filters: [{ name: t("dialog.signal", "取り込んだ信号"), extensions: SIGNAL_EXTS }, { name: t("dialog.all", "すべて"), extensions: ["*"] }] });
    if (typeof p === "string") onpick(p);
  }
  async function pickChroma() {
    const p = await open({ filters: [{ name: "TBC", extensions: ["tbc"] }] });
    if (typeof p === "string") edit((s) => (s.chroma = p));
  }
  async function load() {
    if (!spec) return;
    opening = true;
    failure = "";
    try {
      await invoke("open_source", { req: { kind: "signal", spec: $state.snapshot(spec) } });
      onclose();
    } catch (e) {
      failure = engineMessage(String(e));
    } finally {
      opening = false;
    }
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    }
    e.stopPropagation();
  }
</script>

<div class="wizard" role="dialog" aria-modal="true" aria-label={t("signal.title", "信号を読み込む")} tabindex="-1" bind:this={root} onkeydown={onKey}>
  <header>
    <h2>{t("signal.title", "信号を読み込む")}</h2>
    <span class="file" title={file}>{name}</span>
    <span class="muted">{size}</span>
    <button onclick={pick}>{t("signal.pick", "別のファイル…")}</button>
  </header>

  <section class="form">
    <ol>
      {#each STEPS as s, i (i)}
        <li><button class:on={step === i} aria-current={step === i ? "step" : undefined} disabled={!spec} onclick={() => (step = i)}>{i + 1}. {s}</button></li>
      {/each}
    </ol>
    {#if spec}
      <div class="fields">
        {#if step === 0}
          <p class="guess" aria-live="polite">
            {#if guess === "busy"}
              {t("signal.guess.busy", "中身から読み方を調べています…")}
            {:else if guess === "found"}
              {t("signal.guess.found", "{kind}・{standard}・{rate} MHz と判定しました", { kind: kindName, standard: spec.standard.toUpperCase(), rate: mhz(spec.sample_rate) })}
            {:else if guess === "none"}
              {t("signal.guess.none", "中身からは判別できませんでした。種類を選び、次の画面で読み方を合わせてください")}
            {/if}
          </p>
          {#each KINDS as [kind, label, note] (kind)}
            <label class="kind">
              <input type="radio" name="signal-kind" checked={spec.kind === kind} onchange={() => setKind(kind)} />
              <span>{label}<small>{note}</small></span>
            </label>
          {/each}
          {#if info?.spec.kind !== "tbc" && guess !== "busy"}
            <button onclick={detect}>{t("signal.guess.again", "もう一度判別")}</button>
          {/if}
        {:else if step === 1}
          <label class="row">
            <span>{t("signal.standard", "テレビ方式")}</span>
            <select value={spec.standard} onchange={(e) => setMedium(mediumId, e.currentTarget.value as Standard)}>
              <option value="ntsc">NTSC</option>
              <option value="pal">PAL</option>
            </select>
          </label>
          {#if spec.kind === "tbc"}
            <div class="row">
              <span>{t("signal.chroma", "色のファイル")}</span>
              <span class="file" title={spec.chroma ?? ""}>{spec.chroma?.replace(/^.*[\\/]/, "") ?? t("signal.chroma.none", "なし (輝度と同じファイル)")}</span>
              <button onclick={pickChroma}>{t("signal.choose", "選ぶ…")}</button>
              {#if spec.chroma}<button onclick={() => edit((s) => (s.chroma = null))}>{t("signal.chroma.clear", "使わない")}</button>{/if}
            </div>
          {:else}
            {#if spec.kind === "rf"}
              <label class="row">
                <span>{t("signal.medium", "媒体")}</span>
                <select value={mediumId} onchange={(e) => { mediumId = e.currentTarget.value; setMedium(mediumId); }}>
                  {#each Object.entries(MEDIA) as [id, label] (id)}<option value={id}>{label}</option>{/each}
                </select>
              </label>
            {/if}
            <label class="row">
              <span>{t("signal.rate", "標本化周波数")}</span>
              <span class="num"><input type="number" min="8" max="200" step="any" list="signal-rates" value={mhz(spec.sample_rate)} onchange={(e) => number(e, (s, v) => (s.sample_rate = v * 1e6))} /> MHz</span>
            </label>
            <datalist id="signal-rates">{#each RATES as r (r)}<option value={r}></option>{/each}</datalist>
            {#if rateOff && quality}
              <p class="hint">
                {t("signal.rate.measured", "ライン周期から求めると {rate} MHz です", { rate: mhz(quality.measured_rate) })}
                <button onclick={() => edit((s) => (s.sample_rate = Math.round(quality!.measured_rate)))}>{t("signal.rate.use", "この値にする")}</button>
              </p>
            {/if}
            {#if spec.sample !== "flac"}
              <label class="row">
                <span>{t("signal.format", "標本の形式")}</span>
                <select value={spec.sample} onchange={(e) => edit((s) => (s.sample = e.currentTarget.value as SampleFormat))}>
                  {#each FORMATS as [v, label] (v)}<option value={v}>{label}</option>{/each}
                </select>
              </label>
              {#if spec.sample !== "packed10"}
                <label class="row">
                  <span>{t("signal.channels", "チャンネル数")}</span>
                  <input type="number" min="1" max="8" step="1" value={spec.channels} onchange={(e) => number(e, (s, v) => { s.channels = Math.min(8, Math.max(1, Math.round(v))); s.channel = Math.min(s.channel, s.channels - 1); })} />
                </label>
              {/if}
            {/if}
            {#if spec.channels > 1}
              <label class="row">
                <span>{t("signal.channel", "使うチャンネル")}</span>
                <select value={spec.channel} onchange={(e) => number(e, (s, v) => (s.channel = v))}>
                  {#each { length: spec.channels } as _, i (i)}<option value={i}>{i + 1}</option>{/each}
                </select>
              </label>
            {/if}
            {#if spec.kind === "composite"}
              <label class="row">
                <span>{t("signal.levels", "信号レベル")}</span>
                <select value={spec.levels.mode} onchange={(e) => setLevels(e.currentTarget.value)}>
                  <option value="auto">{t("signal.levels.auto", "同期の深さに合わせる")}</option>
                  <option value="fixed">{t("signal.levels.fixed", "範囲を指定")}</option>
                </select>
              </label>
              {#if spec.levels.mode === "fixed"}
                <label class="row">
                  <span>{t("signal.levels.lo", "最小の値")}</span>
                  <span class="num"><input type="number" step="any" value={spec.levels.lo} onchange={(e) => number(e, (s, v) => s.levels.mode === "fixed" && (s.levels.lo = v))} /> IRE</span>
                </label>
                <label class="row">
                  <span>{t("signal.levels.hi", "最大の値")}</span>
                  <span class="num"><input type="number" step="any" value={spec.levels.hi} onchange={(e) => number(e, (s, v) => s.levels.mode === "fixed" && (s.levels.hi = v))} /> IRE</span>
                </label>
              {/if}
              <label class="row">
                <span>{t("signal.invert", "極性を反転")}</span>
                <input type="checkbox" checked={spec.invert} onchange={(e) => edit((s) => (s.invert = e.currentTarget.checked))} />
              </label>
            {:else}
              <details>
                <summary>{t("signal.fm", "FM の復調を調整")}</summary>
                {#each [["sync_mhz", t("signal.fm.sync", "同期先端の搬送波"), "MHz"], ["white_mhz", t("signal.fm.white", "白の搬送波"), "MHz"], ["video_bw_mhz", t("signal.fm.bw", "映像の帯域"), "MHz"], ["color_under_khz", t("signal.fm.under", "低域変換した色の搬送波"), "kHz"], ["t1_us", t("signal.fm.t1", "ディエンファシス T1"), "µs"], ["t2_us", t("signal.fm.t2", "ディエンファシス T2"), "µs"]] as const as [key, label, unit] (key)}
                  <label class="row">
                    <span>{label}</span>
                    <span class="num"><input type="number" min="0" step="any" value={Number(spec.rf[key].toFixed(4))} onchange={(e) => number(e, (s, v) => (s.rf[key] = v))} /> {unit}</span>
                  </label>
                {/each}
              </details>
            {/if}
          {/if}
        {:else}
          <dl>
            <dt>{t("signal.step.kind", "信号の種類")}</dt><dd>{kindName}</dd>
            <dt>{t("signal.standard", "テレビ方式")}</dt><dd>{spec.standard.toUpperCase()}</dd>
            {#if spec.kind !== "tbc"}<dt>{t("signal.rate", "標本化周波数")}</dt><dd>{mhz(spec.sample_rate)} MHz</dd>{/if}
            {#if length}<dt>{t("signal.length", "長さ")}</dt><dd>{time(length)}</dd>{/if}
          </dl>
          <label class="kind">
            <input type="checkbox" checked={spec.through_tape && !!tape} disabled={!tape} onchange={(e) => (spec!.through_tape = e.currentTarget.checked)} />
            <span>{t("signal.tape", "さらにテープへ録画する")}<small>{tape ? t("signal.tape.note", "いまの設定の {format} に通して、劣化を加える。「テープを通す」の設定より、ここでの選択が優先される", { format: tape }) : t("signal.tape.none", "いま選んでいる DV・ベータカムには、信号のまま録画できません")}</small></span>
          </label>
          <p class="muted">{t("signal.noAudio", "音声は再生されません")}</p>
        {/if}
      </div>
    {/if}
    {#if failure}<p class="error" role="alert">{failure}</p>{/if}
    <footer>
      <button onclick={onclose}>{t("signal.cancel", "キャンセル")}</button>
      <span class="grow"></span>
      {#if step > 0}<button onclick={() => step--}>{t("signal.back", "戻る")}</button>{/if}
      {#if step < 2}
        <button class="primary" disabled={!spec} onclick={() => step++}>{t("signal.next", "次へ")}</button>
      {:else}
        <button class="primary" disabled={!spec || opening || !!trouble} onclick={load}>{t("signal.load", "読み込む")}</button>
      {/if}
    </footer>
  </section>

  <section class="view" aria-label={t("signal.preview", "試し読み")}>
    <div class="picture" class:stale={reading}>
      <canvas bind:this={canvas} width="4" height="3" hidden={!shown || !!trouble}></canvas>
      {#if trouble}<p class="error">{trouble}</p>{/if}
    </div>
    <label class="seek">
      <span>{t("signal.position", "位置")}</span>
      <input type="range" min="0" max={Math.max(0, length - 0.3)} step="0.1" disabled={!length} bind:value={seconds} />
      <span class="val">{time(seconds)}{length ? ` / ${time(length)}` : ""}</span>
    </label>
    {#if quality && !trouble}
      <p class="muted">
        {#if spec?.kind !== "tbc"}{t("signal.quality", "同期 {lines} %・色のそろい {burst} %", { lines: Math.round(quality.lines * 100), burst: Math.round(quality.burst * 100) })}{/if}
      </p>
      {#if verdict}<p class="hint" role="status">{verdict}</p>{/if}
    {/if}
  </section>
</div>

<style>
  .wizard {
    position: fixed;
    inset: 0;
    margin: auto;
    width: min(980px, calc(100vw - 24px));
    height: min(620px, calc(100vh - 24px));
    z-index: 100;
    display: grid;
    grid-template: auto minmax(0, 1fr) / minmax(300px, 400px) minmax(0, 1fr);
    background: var(--panel);
    border: 1px solid #3a3e4a;
    border-radius: 8px;
    box-shadow: 0 0 0 100vmax #000a;
    overflow: hidden;
    outline: none;
  }
  header {
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--line);
  }
  h2 {
    margin: 0;
    font-size: 15px;
    white-space: nowrap;
  }
  .file {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  header button {
    margin-left: auto;
  }
  .muted,
  small {
    color: var(--muted);
  }
  .form {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line);
  }
  ol {
    display: flex;
    gap: 4px;
    margin: 0;
    padding: 8px 14px 0;
    list-style: none;
  }
  ol button {
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    background: none;
    color: var(--muted);
  }
  ol button.on {
    border-color: var(--accent);
    color: var(--text);
  }
  .fields {
    flex: 1;
    overflow-y: auto;
    padding: 12px 14px;
  }
  p {
    margin: 0 0 10px;
    line-height: 1.6;
  }
  .guess {
    min-height: 1.6em;
  }
  .kind {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin-bottom: 12px;
  }
  small {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    line-height: 1.5;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 32px;
  }
  .row > span:first-child {
    flex: 0 0 150px;
  }
  .num {
    white-space: nowrap;
  }
  input[type="number"] {
    width: 110px;
    box-sizing: border-box;
    padding: 4px 6px;
    border: 1px solid var(--line);
    border-radius: 4px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .hint {
    color: #e5b567;
  }
  .error {
    color: var(--danger);
  }
  .form > .error {
    margin: 0;
    padding: 8px 14px;
  }
  details {
    margin-top: 8px;
  }
  summary {
    cursor: pointer;
    padding: 4px 0;
  }
  dl {
    display: grid;
    grid-template-columns: 150px 1fr;
    gap: 8px;
    margin: 0 0 18px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  footer {
    display: flex;
    gap: 6px;
    padding: 10px 14px;
    border-top: 1px solid var(--line);
  }
  .grow {
    flex: 1;
  }
  .primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #0b0d12;
    font-weight: 600;
  }
  .primary:disabled {
    opacity: 0.5;
  }
  .view {
    min-width: 0;
    overflow-y: auto;
    padding: 14px;
  }
  .picture {
    display: grid;
    place-items: center;
    aspect-ratio: 4 / 3;
    max-height: 420px;
    margin: 0 auto 10px;
    background: #000;
  }
  .picture canvas {
    width: 100%;
    height: 100%;
    min-height: 0;
  }
  .picture canvas[hidden] {
    display: none;
  }
  .picture.stale canvas {
    opacity: 0.6;
  }
  .picture p {
    margin: 0;
    padding: 20px;
  }
  .seek {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 8px;
    font-variant-numeric: tabular-nums;
  }
  .seek input {
    flex: 1;
    min-width: 0;
  }
  @media (max-width: 760px) {
    .wizard {
      grid-template: auto minmax(0, 1fr) auto / minmax(0, 1fr);
      overflow-y: auto;
    }
    .form {
      border-right: none;
    }
  }
</style>
