<script lang="ts">
  import { numeric } from "#lib/numeric.ts";
  import {
    applyMacro,
    chainSignals,
    isAntennaUsed,
    isCameraUsed,
    isDeckUsed,
    macroBase,
    macroValues,
    rfStages,
    setRfStage,
    setTape,
    useSimplePath,
    type MacroId,
    type RfStage,
    type Signal,
  } from "#lib/simple.ts";
  import { groups, hasTapeSpeeds, isDigitalFormat, type Connection, type Control, type Params, type Standard, type TapeFormat, type TapeSpeed, tunerIn } from "#lib/params.ts";
  import PresetMenu from "#lib/PresetMenu.svelte";
  import { tapePathCategories, type Preset } from "#lib/presets.ts";
  import { pLabel, pOption, sourceName, t } from "#lib/i18n.svelte.ts";

  let {
    params,
    defaults,
    source,
    onPickFile,
    onOpenCamera,
    onSetFormat,
    onSetSpeed,
    onSetStandard,
    onApplyPreset,
  }: {
    params: Params;
    defaults: Params;
    source: string;
    onPickFile: () => void;
    onOpenCamera: () => void;
    onSetFormat: (f: TapeFormat) => void;
    onSetSpeed: (s: TapeSpeed) => void;
    onSetStandard: (s: Standard) => void;
    onApplyPreset: (preset: Preset) => void;
  } = $props();

  /** テープ速度の名前と選択肢は詳細モードと同じ */
  const speedControl = groups.flatMap((g) => g.controls).find((c) => c.path === "deck.tape_speed") as Extract<Control, { kind: "select" }>;

  /** 代替経路 (MUSE / W-VHS / DVD / LD / CED / VCD) が有効な間は経路をいじらせない */
  let altPaths = $derived(params.muse.enabled || params.wvhs.enabled || params.dvd.enabled || params.ld.enabled || params.ced.enabled || params.vcd.enabled);
  let stages = $derived(rfStages(params));
  /** 4 本の接続 (入力→放送, 放送→デッキ, デッキ→放送, 放送→テレビ) の信号 */
  let signals = $derived(chainSignals(params));
  let base = $derived(macroBase(defaults, params));
  let values = $derived(macroValues(params, base));

  const COLORS: Record<Signal, string> = {
    composite: "#e8c545",
    s_video: "#58c4e8",
    component: "#e86a6a",
    direct: "#a0e070",
    rf: "#b8bcc8",
  };
  const CONNECTION_JA: Record<Connection, string> = {
    composite: "コンポジット (映像端子)",
    s_video: "S 映像 (Y/C 分離)",
    component: "コンポーネント (Y, Pb, Pr)",
    direct: "ダイレクト (デジタル / HDMI)",
  };

  function signalLabel(s: Signal) {
    if (s === "rf") return t("simple.link.rf", "RF (放送波)");
    if (s === "composite") return t("simple.link.composite", "コンポジット");
    return pOption("output.connection", s, CONNECTION_JA[s]);
  }

  const altNames = $derived(
    [
      params.muse.enabled ? "MUSE" : "",
      params.wvhs.enabled ? "W-VHS" : "",
      params.dvd.enabled ? "DVD-Video" : "",
      params.ld.enabled ? "LaserDisc" : "",
      params.ced.enabled ? "CED" : "",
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
  /** デッキ以外のモジュール (経路に入っている機器だけ出す) */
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
    { value: "vhs_c", ja: "VHS-C" },
    { value: "svhs_c", ja: "S-VHS-C" },
    { value: "beta", ja: "ベータ (β-II)" },
    { value: "super_beta", ja: "SuperBeta" },
    { value: "video8", ja: "Video8" },
    { value: "hi8", ja: "Hi8" },
    { value: "hi8_xr", ja: "Hi8 XR" },
    { value: "betacam", ja: "ベータカム" },
    { value: "betacam_sp", ja: "ベータカム SP" },
    { value: "umatic", ja: "U マチック" },
    { value: "umatic_sp", ja: "U マチック SP" },
    { value: "type_c", ja: "1 インチ (Type C)" },
  ];
  const CONNECTIONS: { value: Connection; ja: string }[] = [
    { value: "composite", ja: CONNECTION_JA.composite },
    { value: "s_video", ja: CONNECTION_JA.s_video },
    { value: "component", ja: CONNECTION_JA.component },
    { value: "direct", ja: CONNECTION_JA.direct },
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

  function toggleRf(stage: RfStage, e: Event) {
    setRfStage(params, stage, (e.target as HTMLInputElement).checked);
  }
</script>

<header class="head">
  <h2>{t("simple.title", "かんたん接続")}</h2>
  <p class="hint">
    {t(
      "simple.note",
      "上から下へ 1 本の経路です。映像を作るのは入力 (カメラ) だけで、放送とデッキは途中に入れたり外したりできます。",
    )}
  </p>
</header>

<div class="presets">
  <PresetMenu categories={tapePathCategories} onapply={onApplyPreset} />
</div>

{#if altPaths}
  <div class="banner" role="status">
    <p>
      {t("simple.alt", "別の経路（{names}）が有効です。ここで接続を変えるとシンプルなアナログ経路に切り替わります。", {
        names: altNames,
      })}
    </p>
    <button onclick={() => useSimplePath(params)}>{t("simple.alt.apply", "シンプル接続にする")}</button>
  </div>
{/if}

{#snippet link(sig: Signal)}
  <div class="link">
    <span class="wire" style:background={COLORS[sig]}></span>
    <span class="tag">{signalLabel(sig)}</span>
  </div>
{/snippet}

<div class="chain" class:locked={altPaths}>
  <section class="node input">
    <h3>{t("simple.input", "入力")}</h3>
    <div class="row">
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
      <div class="body">
        <p class="src">
          {source ? t("simple.camera.source", "入力: {source}", { source: sourceName(source) }) : t("simple.camera.none", "映像入力なし")}
        </p>
        <div class="btns">
          <button onclick={onPickFile}>{t("simple.camera.file", "映像ファイル…")}</button>
          <button onclick={onOpenCamera}>{t("simple.camera.live", "ライブカメラ…")}</button>
        </div>
        <label class="check">
          <input type="checkbox" bind:checked={params.camera.enabled} />
          {t("simple.camera.tube", "撮像管を通す")}
        </label>
      </div>
    </div>
  </section>

  {@render link(signals[0])}

  <section class="node rf" class:off={!stages.before}>
    <div class="node-head">
      <svg class="art mini" viewBox="0 0 40 40" aria-hidden="true">
        <line x1="20" y1="10" x2="20" y2="34" stroke="var(--muted)" stroke-width="2" />
        <line x1="8" y1="34" x2="32" y2="34" stroke="var(--muted)" stroke-width="2" />
        <line x1="11" y1="12" x2="29" y2="12" stroke="var(--muted)" stroke-width="1.6" />
        <line x1="8" y1="18" x2="32" y2="18" stroke="var(--accent)" stroke-width="1.6" />
        <line x1="5" y1="24" x2="35" y2="24" stroke="var(--accent)" stroke-width="1.6" />
        <path d="M20 34 C 24 38, 30 38, 34 35" fill="none" stroke="var(--muted)" stroke-width="1.4" stroke-dasharray="3 2" />
      </svg>
      <h3>{t("simple.rf.before", "放送 (送信所)")}</h3>
    </div>
    <label class="check">
      <input type="checkbox" checked={stages.before} onchange={(e) => toggleRf("before", e)} />
      {t("simple.rf.before.toggle", "放送波に載せる")}
    </label>
    <p class="note">
      {t("simple.rf.before.note", "受信アンテナの劣化 (スノー・ゴースト・妨害) を録画前の信号に掛けます。")}
    </p>
  </section>

  {@render link(signals[1])}

  <section class="node deck" class:off={!params.tape.enabled}>
    <div class="node-head">
      <svg class="art mini wide" viewBox="0 0 80 40" aria-hidden="true">
        <rect x="2" y="8" width="76" height="26" rx="4" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
        <rect x="8" y="13" width="28" height="6" rx="1.5" fill="var(--bg)" stroke="var(--muted)" stroke-width="1" />
        <rect x="42" y="13" width="28" height="6" rx="1.5" fill="none" stroke="var(--accent)" stroke-width="1.2" />
        <g stroke="var(--muted)" stroke-width="1.1" fill="none">
          <circle cx="12" cy="27" r="2.6" />
          <rect x="20" y="24.5" width="5" height="5" rx="1" />
          <path d="M30 24.5 l5 2.5 -5 2.5 z" />
          <circle cx="64" cy="27" r="2.2" />
          <circle cx="70" cy="27" r="2.2" />
        </g>
      </svg>
      <h3>{t("simple.deck", "デッキ")}</h3>
    </div>
    <label class="check">
      <input type="checkbox" checked={params.tape.enabled} onchange={(e) => setTape(params, (e.target as HTMLInputElement).checked)} />
      {t("simple.deck.toggle", "テープを通す")}
    </label>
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
    {#if hasTapeSpeeds(params.tape.format)}
      <label class="field">
        {pLabel(speedControl.path, speedControl.label)}
        <select value={params.deck.tape_speed} onchange={(e) => onSetSpeed((e.target as HTMLSelectElement).value as TapeSpeed)}>
          {#each speedControl.options as o (o.value)}<option value={o.value}>{pOption(speedControl.path, o.value, o.label)}</option>{/each}
        </select>
      </label>
    {/if}
    {#if isDigitalFormat(params.tape.format)}
      <p class="note">{t("simple.deck.digital", "DV は詳細モードで設定します")}</p>
    {/if}
  </section>

  {@render link(signals[2])}

  <section class="node rf" class:off={!stages.after}>
    <div class="node-head">
      <svg class="art mini" viewBox="0 0 40 40" aria-hidden="true">
        <line x1="20" y1="10" x2="20" y2="34" stroke="var(--muted)" stroke-width="2" />
        <line x1="8" y1="34" x2="32" y2="34" stroke="var(--muted)" stroke-width="2" />
        <line x1="11" y1="12" x2="29" y2="12" stroke="var(--muted)" stroke-width="1.6" />
        <line x1="8" y1="18" x2="32" y2="18" stroke="var(--accent)" stroke-width="1.6" />
        <line x1="5" y1="24" x2="35" y2="24" stroke="var(--accent)" stroke-width="1.6" />
        <path d="M20 34 C 24 38, 30 38, 34 35" fill="none" stroke="var(--muted)" stroke-width="1.4" stroke-dasharray="3 2" />
      </svg>
      <h3>{t("simple.rf.after", "RF (デッキ→テレビ)")}</h3>
    </div>
    <label class="check">
      <input type="checkbox" checked={stages.after} onchange={(e) => toggleRf("after", e)} />
      {t("simple.rf.after.toggle", "RF ケーブルで送る")}
    </label>
    <p class="note">
      {t("simple.rf.after.note", "デッキの出力を RF 変調してテレビのアンテナ入力へ送ります (ケーブル種別はコンポジット固定)。")}
    </p>
  </section>

  {@render link(signals[3])}

  <section class="node tv">
    <div class="node-head">
      <svg class="art mini wide" viewBox="0 0 80 40" aria-hidden="true">
        <rect x="2" y="2" width="58" height="36" rx="5" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.2" />
        <rect x="7" y="7" width="48" height="26" rx="3" fill="var(--bg)" stroke="var(--muted)" stroke-width="1" />
        <g stroke="var(--muted)" stroke-width="0.8" opacity="0.35">
          <line x1="7" y1="12" x2="55" y2="12" />
          <line x1="7" y1="17" x2="55" y2="17" />
          <line x1="7" y1="22" x2="55" y2="22" />
          <line x1="7" y1="27" x2="55" y2="27" />
        </g>
        <circle cx="68" cy="12" r="4" fill="var(--panel)" stroke="var(--accent)" stroke-width="1.1" />
        <circle cx="68" cy="26" r="4" fill="var(--panel)" stroke="var(--muted)" stroke-width="1.1" />
      </svg>
      <h3>{t("simple.tv", "テレビ")}</h3>
    </div>
    <label class="field">
      {t("simple.tv.system", "方式")}
      <select value={params.standard} onchange={(e) => onSetStandard((e.target as HTMLSelectElement).value as Standard)}>
        <option value="ntsc">NTSC (525 / 59.94 Hz)</option>
        <option value="pal">PAL-B/G (625 / 50 Hz)</option>
      </select>
    </label>
    {#if params.tape.enabled && params.tape.format === "type_c" && !tunerIn(params)}
      <p class="note">{t("simple.tv.typeC", "1 インチ (Type C) のデッキの出力はコンポジット固定です。")}</p>
    {:else if !tunerIn(params)}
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
      <p class="note">{t("simple.tv.rfNote", "RF 接続ではコンポジット固定です。")}</p>
    {/if}
  </section>
</div>

{#snippet knob(k: Knob)}
  <label class="knob" data-tip={knobTitle(k)}>
    <span class="kname">{t(k.label, k.ja)}</span>
    <input
      type="range"
      use:numeric
      min="0"
      max="100"
      step="1"
      disabled={altPaths}
      value={Math.round(values[k.id])}
      oninput={(e) => applyMacro(params, base, k.id, Number((e.target as HTMLInputElement).value))}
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
      <div class="knobs" class:locked={altPaths}>
        {#each DECK_KNOBS as k (k.id)}{@render knob(k)}{/each}
      </div>
      <details class="acc">
        <summary>{t("simple.accuracy", "高精度オプション（処理時間が増える）")}</summary>
        <label class="check">
          <input
            type="checkbox"
            checked={params.tape.luma_model === "fm"}
            data-tip={t("simple.accuracy.fm.title", "変調→伝送路→復調を計算する（簡易ノイズモデルより遅いが正確）")}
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
      <div class="knobs" class:one={m.knobs.length === 1} class:locked={altPaths}>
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
    position: relative;
    display: flex;
    margin-bottom: 8px;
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
  .locked {
    opacity: 0.45;
    pointer-events: none;
  }
  /* 入力 → 放送 → デッキ → 放送 → テレビ の 1 本の経路 */
  .chain {
    border: 1px solid var(--line);
    border-radius: 8px;
    background: #12141a;
    padding: 8px 10px;
    margin-bottom: 10px;
  }
  .node {
    border: 1px solid var(--line);
    border-radius: 8px;
    background: #191b21;
    padding: 6px 8px 8px;
  }
  /* 経路から外れている区間。切り替えのチェックボックスは触れるように薄くしない */
  .node.off {
    border-style: dashed;
    background: #14161b;
  }
  .node.off > :not(.check) {
    opacity: 0.45;
  }
  .node h3 {
    margin: 0 0 4px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
  }
  .node-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .node-head h3 {
    margin: 0;
  }
  .row {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    flex: 1;
  }
  .art {
    width: 84px;
    max-width: 40%;
    height: auto;
    flex: none;
  }
  .art.mini {
    width: 34px;
  }
  .art.mini.wide {
    width: 58px;
  }
  .src {
    margin: 0;
    color: var(--muted);
    font-size: 10.5px;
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
    color: var(--text);
    font-size: 11.5px;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    color: var(--muted);
    justify-content: space-between;
  }
  .field select {
    min-width: 0;
    flex: 1;
    max-width: 210px;
    padding: 3px 6px;
  }
  .note {
    margin: 2px 0 0;
    color: var(--muted);
    font-size: 10.5px;
    line-height: 1.5;
  }
  /* ノード間の接続 (1 本の線 + 信号の種類) */
  .link {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 24px;
    padding-left: 18px;
  }
  .wire {
    width: 5px;
    height: 100%;
    border-radius: 3px;
    box-shadow: 0 0 0 1px #0b0d12;
  }
  .tag {
    color: var(--muted);
    font-size: 10px;
    letter-spacing: 0.02em;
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
