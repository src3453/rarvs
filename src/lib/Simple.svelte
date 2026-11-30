<script lang="ts">
  import {
    applyMacro,
    applyPatch,
    canConnect,
    connect,
    isAntennaUsed,
    isCameraUsed,
    isDeckUsed,
    macroBase,
    macroValues,
    readPatch,
    simplePresets,
    type MacroId,
    type PortId,
  } from "#lib/simple.ts";
  import { isDigitalFormat, type Connection, type Params, type Standard, type TapeFormat } from "#lib/params.ts";
  import { pOption, pPreset, t } from "#lib/i18n.svelte.ts";

  let {
    params,
    defaults,
    source,
    onPickFile,
    onOpenCamera,
    onSetFormat,
    onSetStandard,
    onApplyPreset,
  }: {
    params: Params;
    defaults: Params;
    source: string;
    onPickFile: () => void;
    onOpenCamera: () => void;
    onSetFormat: (f: TapeFormat) => void;
    onSetStandard: (s: Standard) => void;
    onApplyPreset: (name: string) => void;
  } = $props();

  let patch = $derived(readPatch(params));
  /** つまみの基準値 (既定値 + 方式 + フォーマット)。つまみを動かしても変わらない */
  let base = $derived(macroBase(defaults, params));
  let values = $derived(macroValues(params, base));

  // ---- ケーブル ----
  let patchEl = $state<HTMLDivElement>();
  let portPos = $state<Record<string, { x: number; y: number }>>({});
  let pending = $state<PortId | null>(null);
  let drag = $state<{ from: PortId; x: number; y: number; moved: boolean } | null>(null);
  /** ドラッグの直後に発火するクリックを 1 回だけ捨てる */
  let suppressClick = false;

  function measure() {
    if (!patchEl) return;
    const r = patchEl.getBoundingClientRect();
    const next: Record<string, { x: number; y: number }> = {};
    for (const el of patchEl.querySelectorAll<HTMLElement>("[data-port]")) {
      const b = el.getBoundingClientRect();
      next[el.dataset.port ?? ""] = { x: b.left - r.left + b.width / 2, y: b.top - r.top + b.height / 2 };
    }
    portPos = next;
  }

  $effect(() => {
    if (!patchEl) return;
    measure();
    const ro = new ResizeObserver(() => measure());
    ro.observe(patchEl);
    return () => ro.disconnect();
  });

  type Cable = { from: PortId; to: PortId; kind: string };

  let cables = $derived.by<Cable[]>(() => {
    const out: Cable[] = [];
    if (params.tape.enabled)
      out.push({
        from: patch.deckIn === "antenna" ? "antenna.out" : "camera.out",
        to: "deck.in",
        kind: patch.deckIn === "antenna" ? "rf" : "composite",
      });
    if (patch.tvIn === "deck") out.push({ from: "deck.out", to: "tv.in", kind: params.output.connection });
    else
      out.push({
        from: patch.tvIn === "camera" ? "camera.out" : "antenna.out",
        to: "tv.in",
        kind: patch.tvIn === "camera" ? "composite" : "rf",
      });
    return out;
  });

  const CABLE_COLORS: Record<string, string> = {
    composite: "#e8c545",
    s_video: "#58c4e8",
    component: "#e86a6a",
    direct: "#a0e070",
    rf: "#b8bcc8",
  };

  function cablePath(a: { x: number; y: number }, b: { x: number; y: number }) {
    const mid = (a.x + b.x) / 2;
    return `M ${a.x} ${a.y} C ${mid} ${a.y}, ${mid} ${b.y}, ${b.x} ${b.y}`;
  }

  const hasCable = (id: PortId) => cables.some((c) => c.from === id || c.to === id);

  // ---- 接続操作 ----
  function patchPoint(e: PointerEvent) {
    const r = patchEl?.getBoundingClientRect();
    return r ? { x: e.clientX - r.left, y: e.clientY - r.top } : { x: 0, y: 0 };
  }

  function portUnder(e: PointerEvent): PortId | null {
    const el = document.elementFromPoint(e.clientX, e.clientY);
    const hit = el instanceof Element ? el.closest<HTMLElement>("[data-port]") : null;
    const id = hit?.dataset.port as PortId | undefined;
    return id?.endsWith(".in") ? id : null;
  }

  function onPortDown(e: PointerEvent, id: PortId) {
    if (patch.alt || !id.endsWith(".out")) return;
    drag = { from: id, ...patchPoint(e), moved: false };
  }

  function onPointerMove(e: PointerEvent) {
    if (!drag) return;
    const p = patchPoint(e);
    if (!drag.moved && Math.hypot(p.x - drag.x, p.y - drag.y) < 4) return;
    drag = { ...drag, x: p.x, y: p.y, moved: true };
    if (pending !== drag.from) pending = drag.from;
  }

  function onPointerUp(e: PointerEvent) {
    if (!drag) return;
    const { from, moved } = drag;
    drag = null;
    if (!moved) return; // クリックとして扱う
    pending = null;
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    const to = portUnder(e);
    if (to) connect(params, from, to);
  }

  function onOutClick(id: PortId) {
    if (suppressClick) {
      suppressClick = false;
      return;
    }
    if (patch.alt) return;
    pending = pending === id ? null : id;
  }

  function onInClick(id: PortId) {
    if (suppressClick) {
      suppressClick = false;
      return;
    }
    if (patch.alt || !pending) return;
    if (connect(params, pending, id)) pending = null;
  }

  const altNames = $derived(
    [
      params.muse.enabled ? "MUSE" : "",
      params.wvhs.enabled ? "W-VHS" : "",
      params.dvd.enabled ? "DVD-Video" : "",
      params.ld.enabled ? "LaserDisc" : "",
      params.vcd.enabled ? "Video CD" : "",
    ]
      .filter(Boolean)
      .join(" · "),
  );

  type Knob = { id: MacroId; label: string; ja: string; title: string; titleJa: string };
  type ModuleSpec = { heading: string; ja: string; knobs: Knob[]; show?: (p: Params) => boolean };
  const DECK_KNOBS: Knob[] = [
    { id: "wear", label: "simple.macro.wear", ja: "劣化度", title: "simple.macro.wear.title", titleJa: "帯域・ドロップアウト・しわ・目詰まりをまとめて進める" },
    { id: "shake", label: "simple.macro.shake", ja: "画面の揺れ", title: "simple.macro.shake.title", titleJa: "ジッタ・ワウ・垂直揺れ・トラッキングずれをまとめて進める" },
    { id: "noise", label: "simple.macro.noise", ja: "ノイズ", title: "simple.macro.noise.title", titleJa: "テープと同期信号の雑音をまとめて増やす" },
    { id: "fade", label: "simple.macro.fade", ja: "色あせ", title: "simple.macro.fade.title", titleJa: "色信号の振幅・低域変換レベル・受像機の色の濃さをまとめて下げる" },
  ];
  /** デッキ以外のモジュール (接続されていない機器は出さない) */
  const EXTRA_MODULES: ModuleSpec[] = [
    {
      heading: "simple.camera",
      ja: "カメラ",
      knobs: [
        { id: "camera_age", label: "simple.macro.cameraAge", ja: "カメラの古さ", title: "simple.macro.cameraAge.title", titleJa: "撮像管の劣化・しみ・レジストレーションずれ・雑音をまとめて進める" },
      ],
      show: isCameraUsed,
    },
    {
      heading: "simple.antenna",
      ja: "アンテナ",
      knobs: [
        { id: "rf_weak", label: "simple.macro.rfWeak", ja: "電波の弱さ", title: "simple.macro.rfWeak.title", titleJa: "スノー・ゴースト・妨害・受信レベルをまとめて悪くする" },
      ],
      show: isAntennaUsed,
    },
    {
      heading: "simple.tv",
      ja: "テレビ",
      knobs: [
        { id: "receiver", label: "simple.macro.receiverAge", ja: "受像機の古さ", title: "simple.macro.receiverAge.title", titleJa: "色差帯域・水平 AFC・色副搬送波 PLL・輪郭・同期のジッタをまとめて古い受像機にする" },
      ],
    },
    {
      heading: "simple.audio",
      ja: "音声",
      knobs: [
        { id: "audio", label: "simple.macro.audio", ja: "音の悪さ", title: "simple.macro.audio.title", titleJa: "ヒス・こもり・ワウ・フラッタ・ドロップアウト・電源ハムをまとめて増やす" },
      ],
      show: (p) => p.audio.enabled,
    },
    {
      heading: "simple.capture",
      ja: "取り込み",
      knobs: [
        { id: "capture", label: "simple.macro.capture", ja: "取り込みの粗さ", title: "simple.macro.capture.title", titleJa: "ビットレート・GOP・動き探索・コマ落ち・ADC ビット数をまとめて粗くする" },
      ],
      show: (p) => p.capture.enabled,
    },
  ];
  const DECK_FORMATS: { value: TapeFormat; ja: string }[] = [
    { value: "vhs", ja: "VHS" },
    { value: "svhs", ja: "S-VHS" },
    { value: "beta", ja: "ベータ (β-II)" },
    { value: "super_beta", ja: "SuperBeta" },
    { value: "video8", ja: "Video8" },
    { value: "hi8", ja: "Hi8" },
  ];
  const CONNECTIONS: { value: Connection; ja: string }[] = [
    { value: "composite", ja: "コンポジット (映像端子)" },
    { value: "s_video", ja: "S 映像 (Y/C 分離)" },
    { value: "component", ja: "コンポーネント (Y, Pb, Pr)" },
    { value: "direct", ja: "ダイレクト (デジタル / HDMI)" },
  ];
  const MAGNETIC: { value: Params["tape"]["magnetic_model"]; ja: string }[] = [
    { value: "tanh", ja: "tanh 飽和" },
    { value: "jiles_atherton", ja: "Jiles–Atherton (ヒステリシス)" },
    { value: "linear", ja: "線形" },
  ];
  const SOLVERS: { value: Params["tape"]["ja_solver"]; ja: string }[] = [
    { value: "table", ja: "表引き (高速)" },
    { value: "exact", ja: "厳密 (RK4)" },
  ];
  const OVERSAMPLES: { value: Params["tape"]["ja_oversample"]; ja: string }[] = [
    { value: "x4", ja: "4 倍 (高速)" },
    { value: "x8", ja: "8 倍" },
    { value: "x16", ja: "16 倍 (高精度)" },
  ];

  const knobTitle = (k: Knob) => `${t(k.title, k.titleJa)}\n${t("simple.macro.reset", "ダブルクリックで標準")}`;

  /** つまみを動かす。カメラの古さを上げたら撮像管を自動で有効にする */
  function onKnob(id: MacroId, e: Event) {
    const v = Number((e.target as HTMLInputElement).value);
    applyMacro(params, base, id, v);
    if (id === "camera_age" && v > 0) params.camera.enabled = true;
  }
</script>

<svelte:window onpointermove={onPointerMove} onpointerup={onPointerUp} onkeydown={(e) => e.key === "Escape" && ((pending = null), (drag = null))} />

<header class="head">
  <h2>{t("simple.title", "かんたん接続")}</h2>
  <p class="hint">
    {t("simple.note", "出力→入力の順にクリックするか、ケーブルをドラッグして繋ぎ変えます。接続はすぐにプレビューへ反映されます。")}
  </p>
</header>

<div class="presets">
  <span>{t("simple.presets", "プリセット")}</span>
  {#each simplePresets as name (name)}
    <button onclick={() => onApplyPreset(name)} title={pPreset(name)}>{pPreset(name)}</button>
  {/each}
</div>

{#if patch.alt}
  <div class="banner" role="status">
    <p>
      {t("simple.alt", "別の経路（{names}）が有効です。ここで接続を変えるとシンプルなアナログ経路に切り替わります。", {
        names: altNames,
      })}
    </p>
    <button
      onclick={() =>
        applyPatch(params, { tvIn: "deck", deckIn: "camera", cable: params.output.connection, alt: true })}
      >
      {t("simple.alt.apply", "シンプル接続にする")}
    </button>
  </div>
{/if}

<div class="patch" class:locked={patch.alt} bind:this={patchEl}>
  <div class="device camera">
    <h3>{t("simple.camera", "カメラ")}</h3>
    <svg class="art" viewBox="0 0 120 80" aria-hidden="true">
      <rect x="6" y="28" width="78" height="34" rx="5" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
      <rect x="16" y="16" width="26" height="13" rx="3" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
      <circle cx="30" cy="45" r="12" fill="var(--bg)" stroke="var(--muted)" stroke-width="1.2" />
      <circle cx="30" cy="45" r="5.5" fill="none" stroke="var(--accent)" stroke-width="1.4" />
      <rect x="52" y="35" width="26" height="9" rx="2" fill="var(--bg)" stroke="var(--muted)" stroke-width="1" />
      <circle cx="92" cy="45" r="10" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
      <circle cx="92" cy="45" r="4" fill="var(--bg)" stroke="var(--muted)" stroke-width="1" />
      <rect x="42" y="20" width="4" height="8" rx="1" fill="var(--muted)" />
    </svg>
    <p class="src">
      {source ? t("simple.camera.source", "入力: {source}", { source }) : t("simple.camera.none", "映像入力なし")}
    </p>
    <div class="btns">
      <button onclick={onPickFile}>{t("simple.camera.file", "映像ファイル…")}</button>
      <button onclick={onOpenCamera}>{t("simple.camera.live", "ライブカメラ…")}</button>
    </div>
    <label class="check">
      <input type="checkbox" bind:checked={params.camera.enabled} />
      {t("simple.camera.tube", "撮像管を通す")}
    </label>
    <button
      class="port out"
      class:pending={pending === "camera.out"}
      class:live={hasCable("camera.out")}
      data-port="camera.out"
      aria-label={`${t("simple.camera", "カメラ")} ${t("simple.port.out", "出力")}`}
      style="right:-13px; top:50%; transform:translateY(-50%)"
      onclick={() => onOutClick("camera.out")}
      onpointerdown={(e) => onPortDown(e, "camera.out")}
    >
      {t("simple.port.out", "出力")}
    </button>
  </div>

  <div class="device antenna">
    <h3>{t("simple.antenna", "アンテナ")}</h3>
    <svg class="art" viewBox="0 0 120 80" aria-hidden="true">
      <line x1="60" y1="16" x2="60" y2="66" stroke="var(--muted)" stroke-width="2.4" />
      <line x1="36" y1="66" x2="84" y2="66" stroke="var(--muted)" stroke-width="2.4" />
      <line x1="42" y1="18" x2="78" y2="18" stroke="var(--muted)" stroke-width="2" />
      <line x1="36" y1="27" x2="84" y2="27" stroke="var(--muted)" stroke-width="2" />
      <line x1="30" y1="36" x2="90" y2="36" stroke="var(--accent)" stroke-width="2" />
      <line x1="24" y1="45" x2="96" y2="45" stroke="var(--accent)" stroke-width="2" />
      <path d="M60 66 C 60 72, 68 74, 74 71" fill="none" stroke="var(--muted)" stroke-width="1.6" stroke-dasharray="3 2.5" />
      <circle cx="76" cy="70" r="3" fill="var(--bg)" stroke="var(--muted)" stroke-width="1.2" />
    </svg>
    <button
      class="port out"
      class:pending={pending === "antenna.out"}
      class:live={hasCable("antenna.out")}
      data-port="antenna.out"
      aria-label={`${t("simple.antenna", "アンテナ")} ${t("simple.port.out", "出力")}`}
      style="left:50%; bottom:-13px; transform:translateX(-50%)"
      onclick={() => onOutClick("antenna.out")}
      onpointerdown={(e) => onPortDown(e, "antenna.out")}
    >
      {t("simple.port.out", "出力")}
    </button>
  </div>

  <div class="device deck">
    <h3>{t("simple.deck", "デッキ")}</h3>
    <svg class="art wide" viewBox="0 0 160 62" aria-hidden="true">
      <rect x="4" y="6" width="152" height="46" rx="5" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
      <rect x="12" y="14" width="58" height="11" rx="2" fill="var(--bg)" stroke="var(--muted)" stroke-width="1" />
      <rect x="76" y="14" width="62" height="11" rx="2" fill="none" stroke="var(--accent)" stroke-width="1.2" />
      <text x="81" y="22.5" font-size="8" font-family="monospace" fill="var(--accent)">PLAY</text>
      <g stroke="var(--muted)" stroke-width="1.2" fill="none">
        <circle cx="18" cy="38" r="4" />
        <rect x="30" y="35" width="7" height="7" rx="1" />
        <rect x="42" y="35" width="7" height="7" rx="1" />
        <path d="M56 35 l7 3.5 -7 3.5 z" />
      </g>
      <g stroke="var(--muted)" stroke-width="1.4" fill="none">
        <circle cx="126" cy="38" r="3.2" />
        <circle cx="136" cy="38" r="3.2" />
        <circle cx="146" cy="38" r="3.2" />
      </g>
    </svg>
    <label class="field">
      {t("simple.deck.format", "フォーマット")}
      <select value={params.tape.format} onchange={(e) => onSetFormat((e.target as HTMLSelectElement).value as TapeFormat)}>
        {#if !DECK_FORMATS.some((f) => f.value === params.tape.format)}
          <option value={params.tape.format} disabled>
            {pOption("tape.format", params.tape.format, params.tape.format)}
          </option>
        {/if}
        {#each DECK_FORMATS as f (f.value)}
          <option value={f.value}>{pOption("tape.format", f.value, f.ja)}</option>
        {/each}
      </select>
    </label>
    {#if isDigitalFormat(params.tape.format)}
      <p class="note">{t("simple.deck.digital", "DV は詳細モードで設定します")}</p>
    {/if}
    <button
      class="port in"
      class:ok={pending !== null && canConnect(pending, "deck.in")}
      class:bad={pending !== null && !canConnect(pending, "deck.in")}
      class:live={hasCable("deck.in")}
      data-port="deck.in"
      aria-label={`${t("simple.deck", "デッキ")} ${t("simple.port.in", "入力")}`}
      style="left:50%; top:-13px; transform:translateX(-50%)"
      onclick={() => onInClick("deck.in")}
    >
      {t("simple.port.in", "入力")}
    </button>
    <button
      class="port out"
      class:pending={pending === "deck.out"}
      class:live={hasCable("deck.out")}
      data-port="deck.out"
      aria-label={`${t("simple.deck", "デッキ")} ${t("simple.port.out", "出力")}`}
      style="left:50%; bottom:-13px; transform:translateX(-50%)"
      onclick={() => onOutClick("deck.out")}
      onpointerdown={(e) => onPortDown(e, "deck.out")}
    >
      {t("simple.port.out", "出力")}
    </button>
  </div>

  <div class="device tv">
    <h3>{t("simple.tv", "テレビ")}</h3>
    <svg class="art wide" viewBox="0 0 160 62" aria-hidden="true">
      <defs>
        <pattern id="tv-scan" width="4" height="2" patternUnits="userSpaceOnUse">
          <rect width="4" height="1" fill="var(--muted)" opacity="0.15" />
        </pattern>
      </defs>
      <rect x="4" y="4" width="118" height="54" rx="7" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
      <rect x="11" y="10" width="98" height="42" rx="4" fill="var(--bg)" stroke="var(--muted)" stroke-width="1" />
      <rect x="11" y="10" width="98" height="42" rx="4" fill="url(#tv-scan)" />
      <circle cx="137" cy="18" r="6" fill="var(--panel)" stroke="var(--accent)" stroke-width="1.2" />
      <circle cx="137" cy="37" r="6" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
      <g stroke="var(--muted)" stroke-width="1" opacity="0.8">
        <line x1="132" y1="50" x2="152" y2="50" />
        <line x1="132" y1="53" x2="152" y2="53" />
        <line x1="132" y1="56" x2="152" y2="56" />
      </g>
    </svg>
    <label class="field">
      {t("simple.tv.system", "方式")}
      <select value={params.standard} onchange={(e) => onSetStandard((e.target as HTMLSelectElement).value as Standard)}>
        <option value="ntsc">NTSC (525 / 59.94 Hz)</option>
        <option value="pal">PAL-B/G (625 / 50 Hz)</option>
      </select>
    </label>
    {#if patch.tvIn === "deck"}
      <label class="field">
        {t("simple.tv.cable", "ケーブル")}
        <select
          value={params.output.connection}
          onchange={(e) => (params.output.connection = (e.target as HTMLSelectElement).value as Connection)}
        >
          {#each CONNECTIONS as c (c.value)}
            <option value={c.value}>{pOption("output.connection", c.value, c.ja)}</option>
          {/each}
        </select>
      </label>
    {:else}
      <p class="note">{t("simple.tv.compositeOnly", "この接続はコンポジット固定です")}</p>
    {/if}
    <button
      class="port in"
      class:ok={pending !== null && canConnect(pending, "tv.in")}
      class:bad={pending !== null && !canConnect(pending, "tv.in")}
      class:live={hasCable("tv.in")}
      data-port="tv.in"
      aria-label={`${t("simple.tv", "テレビ")} ${t("simple.port.in", "入力")}`}
      style="left:50%; top:-13px; transform:translateX(-50%)"
      onclick={() => onInClick("tv.in")}
    >
      {t("simple.port.in", "入力")}
    </button>
  </div>

  <svg class="cables" aria-hidden="true">
    {#each cables as c (c.from + c.to)}
      {@const a = portPos[c.from]}
      {@const b = portPos[c.to]}
      {#if a && b}
        <path class="edge" d={cablePath(a, b)} />
        <path
          d={cablePath(a, b)}
          stroke={CABLE_COLORS[c.kind] ?? "#b8bcc8"}
          stroke-width={c.kind === "rf" ? 6 : 5}
          stroke-linecap="round"
          fill="none"
        />
      {/if}
    {/each}
    {#if drag?.moved}
      {@const from = portPos[drag.from]}
      {#if from}<path class="ghost" d={cablePath(from, { x: drag.x, y: drag.y })} />{/if}
    {/if}
  </svg>
</div>

{#snippet knob(k: Knob)}
  <label class="knob" title={knobTitle(k)}>
    <span class="kname">{t(k.label, k.ja)}</span>
    <input
      type="range"
      min="0"
      max="100"
      step="1"
      disabled={patch.alt}
      value={Math.round(values[k.id])}
      oninput={(e) => onKnob(k.id, e)}
      ondblclick={() => applyMacro(params, base, k.id, 0)}
    />
    <span class="kval">{Math.round(values[k.id])}</span>
  </label>
{/snippet}

{#if isDeckUsed(params)}
  <section class="module">
    <h3>{t("simple.deck", "デッキ")}</h3>
    {#if isDigitalFormat(params.tape.format)}
      <p class="note">{t("simple.deck.digital", "DV は詳細モードで設定します")}</p>
    {:else}
      <div class="knobs" class:locked={patch.alt}>
        {#each DECK_KNOBS as k (k.id)}{@render knob(k)}{/each}
      </div>
      <details class="acc">
        <summary>{t("simple.accuracy", "高精度オプション（処理時間が増える）")}</summary>
        <label class="check">
          <input
            type="checkbox"
            checked={params.tape.luma_model === "fm"}
            title={t("simple.accuracy.fm.title", "変調→伝送路→復調を計算する（簡易ノイズモデルより遅いが正確）")}
            onchange={(e) => (params.tape.luma_model = (e.target as HTMLInputElement).checked ? "fm" : "simple")}
          />
          {t("simple.accuracy.fm", "FM 実変調")}
        </label>
        <label class="field">
          {t("simple.accuracy.magnetic", "磁性体モデル")}
          <select
            value={params.tape.magnetic_model}
            onchange={(e) => (params.tape.magnetic_model = (e.target as HTMLSelectElement).value as Params["tape"]["magnetic_model"])}
          >
            {#each MAGNETIC as m (m.value)}
              <option value={m.value}>{pOption("tape.magnetic_model", m.value, m.ja)}</option>
            {/each}
          </select>
        </label>
        {#if params.tape.magnetic_model === "jiles_atherton"}
          <label class="field">
            {t("simple.accuracy.solver", "J-A の解き方")}
            <select
              value={params.tape.ja_solver}
              onchange={(e) => (params.tape.ja_solver = (e.target as HTMLSelectElement).value as Params["tape"]["ja_solver"])}
            >
              {#each SOLVERS as s (s.value)}
                <option value={s.value}>{pOption("tape.ja_solver", s.value, s.ja)}</option>
              {/each}
            </select>
          </label>
          <label class="field">
            {t("simple.accuracy.oversample", "J-A オーバーサンプリング")}
            <select
              value={params.tape.ja_oversample}
              onchange={(e) => (params.tape.ja_oversample = (e.target as HTMLSelectElement).value as Params["tape"]["ja_oversample"])}
            >
              {#each OVERSAMPLES as o (o.value)}
                <option value={o.value}>{pOption("tape.ja_oversample", o.value, o.ja)}</option>
              {/each}
            </select>
          </label>
        {/if}
        <label class="check">
          <input type="checkbox" bind:checked={params.tbc.enabled} />
          {t("simple.accuracy.tbc", "TBC")}
        </label>
        <p class="note">
          {t("simple.accuracy.note", "FM 実変調・磁性体モデル・TBC は詳細モードと共有され、つまみでは変更されません。")}
        </p>
      </details>
    {/if}
  </section>
{/if}

{#each EXTRA_MODULES as m (m.heading)}
  {#if !m.show || m.show(params)}
    <section class="module">
      <h3>{t(m.heading, m.ja)}</h3>
      <div class="knobs" class:one={m.knobs.length === 1} class:locked={patch.alt}>
        {#each m.knobs as k (k.id)}{@render knob(k)}{/each}
      </div>
    </section>
  {/if}
{/each}

<style>
  .head h2 {
    margin: 0 0 2px;
    font-size: 13px;
    font-weight: 600;
  }
  .hint {
    margin: 0 0 8px;
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.5;
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    align-items: center;
    margin-bottom: 8px;
  }
  .presets > span {
    color: var(--muted);
    font-size: 11.5px;
    margin-right: 2px;
  }
  .presets button {
    padding: 2px 8px;
    font-size: 11.5px;
  }
  .banner {
    border: 1px solid #6b5320;
    background: #2a2313;
    border-radius: 6px;
    padding: 6px 8px;
    margin-bottom: 8px;
  }
  .banner p {
    margin: 0 0 6px;
    font-size: 11.5px;
    line-height: 1.5;
  }
  .patch {
    position: relative;
    user-select: none;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 62px 26px;
    padding: 14px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: #12141a;
    margin-bottom: 10px;
  }
  .locked {
    opacity: 0.45;
    pointer-events: none;
  }
  .device {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    padding: 6px 8px 8px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: #191b21;
  }
  .device.deck,
  .device.tv {
    grid-column: 1 / -1;
  }
  .device h3 {
    margin: 0;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
    align-self: flex-start;
  }
  .art {
    width: 100%;
    max-width: 132px;
    height: auto;
  }
  .art.wide {
    max-width: 186px;
  }
  .src {
    margin: 0;
    color: var(--muted);
    font-size: 10.5px;
    text-align: center;
    word-break: break-all;
  }
  .btns {
    display: flex;
    gap: 4px;
  }
  .btns button {
    padding: 2px 6px;
    font-size: 11px;
  }
  .check {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--muted);
    font-size: 11.5px;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    color: var(--muted);
    align-self: stretch;
    justify-content: space-between;
  }
  .field select {
    min-width: 0;
    flex: 1;
    max-width: 200px;
    padding: 3px 6px;
  }
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 11px;
    line-height: 1.5;
  }
  .port {
    position: absolute;
    z-index: 2;
    width: 22px;
    height: 22px;
    padding: 0;
    display: grid;
    place-items: center;
    border-radius: 50%;
    border: 1px solid #585e6c;
    background: #2a2d36;
    color: var(--muted);
    font-size: 8.5px;
    line-height: 1;
    cursor: grab;
    touch-action: none;
  }
  .port.in {
    cursor: default;
  }
  .port.live {
    border-color: var(--accent);
    color: var(--text);
  }
  .port.pending {
    border-color: var(--accent);
    color: var(--accent);
    box-shadow: 0 0 0 3px rgba(90, 169, 255, 0.25);
  }
  .port.ok {
    border-color: var(--accent);
    color: var(--accent);
  }
  .port.bad {
    cursor: not-allowed;
  }
  .cables {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    pointer-events: none;
    z-index: 1;
  }
  .cables .edge {
    fill: none;
    stroke: var(--bg);
    stroke-width: 8;
    stroke-linecap: round;
  }
  .cables .ghost {
    fill: none;
    stroke: var(--muted);
    stroke-width: 3;
    stroke-dasharray: 6 5;
  }
  .module {
    border-top: 1px solid var(--line);
    padding: 8px 0 4px;
  }
  .module h3 {
    margin: 0 0 6px;
    font-size: 12px;
    font-weight: 600;
  }
  .knobs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px 12px;
  }
  .knobs.one {
    grid-template-columns: 1fr;
  }
  .knob {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 30px;
    grid-template-rows: auto auto;
    align-items: center;
    gap: 1px 6px;
  }
  .kname {
    grid-column: 1 / -1;
    color: var(--muted);
    font-size: 11.5px;
  }
  .knob input {
    width: 100%;
    grid-column: 1 / 2;
  }
  .kval {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  details.acc {
    border-top: 1px solid var(--line);
    margin-top: 8px;
    padding-top: 6px;
  }
  details.acc summary {
    cursor: pointer;
    font-weight: 600;
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
