<script lang="ts">
  // 選んだ OSD の要素の属性
  import { invoke } from "@tauri-apps/api/core";
  import { WEB } from "#lib/web.ts";
  import { open } from "@tauri-apps/plugin-dialog";
  import { engineMessage, t } from "#lib/i18n.svelte.ts";
  import { numeric } from "#lib/numeric.ts";
  import ColorField from "#lib/ColorField.svelte";
  import {
    BUILTIN_FONTS, IMAGE_FILES, SMOOTHINGS, TOKENS, addGraphic, allElements, battery, cassette, isFontFile, isKanjiRom, newGraphic, usedScale,
    type OsdElement, type OsdParams, type OsdStage,
  } from "#lib/osd.ts";

  let {
    e = $bindable(),
    osd = $bindable(),
    onedit,
  }: { e: OsdElement; osd: OsdParams; onedit: (id: string) => void } = $props();

  /** 信号の流れの順 */
  const STAGES: { value: OsdStage; key: string; ja: string; help: string; helpJa: string }[] = [
    { value: "tape", key: "osdEd.stage.tape", ja: "テープの前", help: "osdEd.stage.tape.help", helpJa: "映像と一緒にテープに記録する。テープの劣化をすべて受ける (カメラの日付など)" },
    { value: "composite", key: "osdEd.stage.composite", ja: "テープの後", help: "osdEd.stage.composite.help", helpJa: "再生デッキが出力に重ねる。テープでは劣化せず、その後の RF・受像機の処理は受ける" },
    { value: "capture", key: "osdEd.stage.capture", ja: "取り込みの前", help: "osdEd.stage.capture.help", helpJa: "受像した映像に重ねる。キャプチャの圧縮だけを受ける" },
    { value: "direct", key: "osdEd.stage.direct", ja: "最後", help: "osdEd.stage.direct.help", helpJa: "すべての処理の後に重ねる。劣化しない" },
  ];
  const stage = $derived(STAGES.find((s) => s.value === e.stage)!);

  const isFile = $derived(isFontFile(e.font));
  let fontStatus = $state<{ text: string; error: boolean } | null>(null);
  $effect(() => {
    const [path, index] = [e.font, e.font_index];
    fontStatus = null;
    if (!isFontFile(path)) return;
    let stale = false;
    invoke<string>("check_font", { path, index })
      .then((name) => !stale && (fontStatus = { text: engineMessage(name), error: false }))
      .catch((x) => !stale && (fontStatus = { text: t("font.fallback", "{error} (内蔵フォントで表示中)", { error: engineMessage(String(x)) }), error: true }));
    return () => {
      stale = true;
    };
  });

  async function setFont(v: string) {
    if (v !== "file") {
      e.font = v;
      if (isKanjiRom(v)) e.smoothing = "none";
      return;
    }
    const target = e;
    const file = await open({
      filters: [
        { name: t("dialog.font", "フォント"), extensions: ["ttf", "otf", "ttc", "otc"] },
        { name: t("dialog.all", "すべて"), extensions: ["*"] },
      ],
    });
    if (typeof file === "string") target.font = file;
  }

  let area = $state<HTMLTextAreaElement>();
  function insert(token: string) {
    if (e.content.type !== "text") return;
    const v = e.content.text;
    const [a, b] = area ? [area.selectionStart, area.selectionEnd] : [v.length, v.length];
    e.content.text = v.slice(0, a) + token + v.slice(b);
    area?.focus();
  }

  const graphic = $derived(e.content.type === "graphic" ? osd.graphics.find((g) => g.id === (e.content as { graphic: string }).graphic) : undefined);
  function pickGraphic(v: string) {
    if (e.content.type !== "graphic") return;
    const made =
      v === "+blank" ? newGraphic(t("osdEd.name.graphic", "ドット絵"))
      : v === "+cassette" ? cassette(t("osdEd.name.tapeIcon", "テープ"))
      : v === "+battery" ? battery(t("osdEd.name.battery", "バッテリー"))
      : null;
    e.content.graphic = made ? addGraphic(osd.graphics, made) : v;
    if (v === "+blank") onedit(e.content.graphic);
  }
  function removeGraphic() {
    const id = graphic?.id;
    osd.graphics = osd.graphics.filter((g) => g.id !== id);
  }
  const users = $derived(graphic ? allElements(osd).filter((x) => x.content.type === "graphic" && x.content.graphic === graphic.id).length : 0);

  async function pickImage() {
    const target = e.content;
    if (target.type !== "image") return;
    const file = await open({ filters: [{ name: t("dialog.image", "画像"), extensions: IMAGE_FILES }] });
    if (typeof file === "string") target.path = file;
  }

  const smoothing = $derived(SMOOTHINGS.find((s) => s.value === e.smoothing)!);
  /** 補間は、なめらかに描く外部フォントとメーターには効かない */
  const dotted = $derived(e.content.type === "graphic" || (e.content.type === "text" && (e.font === "5x7" || isKanjiRom(e.font) || (isFile && e.font_dots > 0))));
  const DOUBLES = [
    { w: 1, h: 1, key: "osdEd.double.none", ja: "等倍" },
    { w: 2, h: 1, key: "osdEd.double.wide", ja: "横倍角" },
    { w: 1, h: 2, key: "osdEd.double.tall", ja: "縦倍角" },
    { w: 2, h: 2, key: "osdEd.double.both", ja: "4 倍角" },
  ];
  const show = (v: number, step: number) => (step >= 1 ? String(Math.round(v)) : v.toFixed(step >= 0.1 ? 1 : 2));
</script>

{#snippet range(label: string, o: Record<string, any>, key: string, min: number, max: number, step: number, unit = "", scale = 1, tip = "")}
  <label class="row" data-tip={tip}>
    <span class="name">{label}</span>
    <input type="range" use:numeric min={min} max={max} {step} value={o[key] * scale} oninput={(x) => (o[key] = Number(x.currentTarget.value) / scale)} />
    <span class="val">{show(o[key] * scale, step)}{unit ? ` ${unit}` : ""}</span>
  </label>
{/snippet}
{#snippet check(label: string, o: Record<string, any>, key: string)}
  <label class="check"><input type="checkbox" checked={o[key]} onchange={(x) => (o[key] = x.currentTarget.checked)} />{label}</label>
{/snippet}

<label class="row wide">
  <span class="name">{t("osdEd.elementName", "名前")}</span>
  <input type="text" bind:value={e.name} />
</label>

<h3>{t("osdEd.stage", "重ねる場所")}</h3>
<div class="segments" role="group" aria-label={t("osdEd.stage", "重ねる場所")}>
  {#each STAGES as s (s.value)}
    <button class:on={e.stage === s.value} aria-pressed={e.stage === s.value} onclick={() => (e.stage = s.value)}>{t(s.key, s.ja)}</button>
  {/each}
</div>
<p class="note">{t(stage.help, stage.helpJa)}</p>

{#if e.content.type === "text"}
  <h3>{t("osdEd.text", "文字")}</h3>
  <textarea rows="3" spellcheck="false" bind:this={area} bind:value={e.content.text} aria-label={t("osdEd.text", "文字")}
    data-tip={t("osdEd.text.title", "改行できる。<color=#f00>…</color> <size=3>…</size> <width=2>…</width> <height=2>…</height> <spacing=8>…</spacing> <leading=4>…</leading> <blink>…</blink> で一部だけ変えられる")}></textarea>
  <select
    class="full"
    aria-label={t("osdEd.insert", "値を差し込む…")}
    onchange={(x) => {
      insert(x.currentTarget.value);
      x.currentTarget.selectedIndex = 0;
    }}
  >
    <option value="" selected disabled>{t("osdEd.insert", "値を差し込む…")}</option>
    {#each TOKENS as k}<option value={k.token}>{t(k.key, k.ja)}</option>{/each}
  </select>
  <label class="row wide">
    <span class="name">{t("osdEd.font", "フォント")}</span>
    <select value={isFile ? "current" : e.font} onchange={(x) => { const v = x.currentTarget.value; x.currentTarget.value = isFile ? "current" : e.font; setFont(v); }}>
      {#each BUILTIN_FONTS as f (f.value)}<option value={f.value}>{t(f.key, f.ja)}</option>{/each}
      {#if isFile}<option value="current">{e.font.replace(/^.*[\\/]/, "")}</option>{/if}
      {#if !WEB}<option value="file">{t("osdEd.font.file", "ファイルを選ぶ…")}</option>{/if}
    </select>
  </label>
  {#if isFile}
    {#if fontStatus}<p class="note" class:err={fontStatus.error}>{fontStatus.text}</p>{/if}
    {#if /\.(ttc|otc)$/i.test(e.font)}{@render range(t("osdEd.fontIndex", "書体の番号"), e, "font_index", 0, 7, 1)}{/if}
    {@render range(t("osdEd.fontDots", "ドット数"), e, "font_dots", 0, 32, 1, "", 1, t("osdEd.fontDots.title", "1 文字の高さを何ドットで描くか。0 はなめらかに描く"))}
  {/if}
{:else if e.content.type === "graphic"}
  <h3>{t("osdEd.dots", "ドット絵")}</h3>
  <div class="line">
    <select class="grow" value={graphic?.id ?? ""} aria-label={t("osdEd.dots", "ドット絵")} onchange={(x) => pickGraphic(x.currentTarget.value)}>
      {#if !graphic}<option value="" disabled>{t("osdEd.noGraphic", "選んでいない")}</option>{/if}
      {#each osd.graphics as g (g.id)}<option value={g.id}>{g.name || g.id}</option>{/each}
      <optgroup label={t("osdEd.addGraphic", "追加")}>
        <option value="+blank">{t("osdEd.graphic.blank", "白紙から描く")}</option>
        <option value="+cassette">{t("osdEd.graphic.cassette", "カセットの絵")}</option>
        <option value="+battery">{t("osdEd.graphic.battery", "バッテリーの絵")}</option>
      </optgroup>
    </select>
    <button disabled={!graphic} onclick={() => graphic && onedit(graphic.id)}>{t("osdEd.draw", "描く")}</button>
    <button disabled={!graphic || users > 1} onclick={removeGraphic} data-tip={users > 1 ? t("osdEd.graphicShared", "ほかの要素も使っている") : ""}>{t("osdEd.remove", "削除")}</button>
  </div>
  {#if graphic && graphic.frames.length > 1}
    <label class="row wide">
      <span class="name">{t("osdEd.drive", "コマの切り替え")}</span>
      <select bind:value={e.content.drive}>
        <option value="fixed">{t("osdEd.drive.fixed", "固定")}</option>
        <option value="animate">{t("osdEd.drive.animate", "順に切り替える")}</option>
        <option value="battery">{t("osdEd.drive.battery", "バッテリーの残り")}</option>
        <option value="tape">{t("osdEd.drive.tape", "テープの残り")}</option>
      </select>
    </label>
    {#if e.content.drive === "fixed"}
      {@render range(t("osdEd.frame", "コマ"), e.content, "frame", 0, graphic.frames.length - 1, 1)}
    {:else if e.content.drive === "animate"}
      {@render range(t("osdEd.fps", "速さ"), e.content, "fps", 0.5, 30, 0.5, t("osdEd.unit.fps", "コマ/秒"))}
    {:else}
      <p class="note">{t("osdEd.drive.note", "最初のコマが空、最後のコマが満タン。")}</p>
    {/if}
  {/if}
{:else if e.content.type === "box"}
  <h3>{t("osdEd.box", "四角")}</h3>
  {@render range(t("osdEd.boxW", "幅"), e.content, "w", 0.5, 100, 0.1, "%")}
  {@render range(t("osdEd.boxH", "高さ"), e.content, "h", 0.5, 100, 0.1, "%")}
{:else if e.content.type === "image"}
  <h3>{t("osdEd.image", "画像")}</h3>
  <div class="line">
    <span class="grow file" data-tip={e.content.path}>{e.content.path.replace(/^.*[\\/]/, "") || t("osdEd.noGraphic", "選んでいない")}</span>
    <button onclick={pickImage}>{t("osdEd.font.file", "ファイルを選ぶ…")}</button>
  </div>
  {@render range(t("osdEd.boxH", "高さ"), e.content, "h", 1, 100, 0.1, "%")}
{:else}
  {@const sound = e.content.source === "audio" || e.content.source === "simulated"}
  <h3>{t("osdEd.meter", "メーター")}</h3>
  <label class="row wide">
    <span class="name">{t("osdEd.source", "示す値")}</span>
    <select bind:value={e.content.source} data-tip={t("osdEd.source.title", "音声が無い入力では、「音声」もシミュレーションの値で動く")}>
      <option value="audio">{t("osdEd.source.audio", "音声")}</option>
      <option value="simulated">{t("osdEd.source.simulated", "音声 (シミュレーション)")}</option>
      <option value="battery">{t("osdEd.drive.battery", "バッテリーの残り")}</option>
      <option value="tape">{t("osdEd.drive.tape", "テープの残り")}</option>
    </select>
  </label>
  <div class="checks">
    {@render check(t("osdEd.vertical", "縦向き"), e.content, "vertical")}
    {#if sound}
      {@render check(t("osdEd.mono", "左右を 1 本に"), e.content, "mono")}
      {@render check(t("osdEd.peakHold", "ピークを残す"), e.content, "peak_hold")}
    {/if}
  </div>
  {@render range(t("osdEd.length", "長さ"), e.content, "length", 4, 128, 1, t("osdEd.unit.dot", "ドット"))}
  {@render range(t("osdEd.thickness", "太さ"), e.content, "thickness", 1, 24, 1, t("osdEd.unit.dot", "ドット"))}
  {#if sound && !e.content.mono}{@render range(t("osdEd.gap", "左右の間隔"), e.content, "gap", 0, 24, 1, t("osdEd.unit.dot", "ドット"))}{/if}
  {@render range(t("osdEd.segments", "区切りの数"), e.content, "segments", 0, 48, 1, "", 1, t("osdEd.segments.title", "0 なら区切らない"))}
  {#if sound}{@render range(t("osdEd.minDb", "下端"), e.content, "min_db", -80, -10, 1, "dB")}{/if}
  {@render range(t("osdEd.highFrom", "色を変える所"), e.content, "high_from", 0, 100, 1, "%", 100)}
  <ColorField label={t("osdEd.colorHigh", "そこから上の色")} bind:value={e.content.color_high} />
  <ColorField label={t("osdEd.colorOff", "消えている所")} optional fallback="#00000080" bind:value={e.content.color_off} />
{/if}

<h3>{t("osdEd.look", "見た目")}</h3>
{#if e.content.type !== "box" && e.content.type !== "image"}{@render range(t("osdEd.size", "大きさ"), e, "size", 1, 8, 1)}{/if}
{#if e.content.type === "text"}
  <div class="segments" role="group" aria-label={t("osdEd.double", "倍角")}>
    {#each DOUBLES as d (d.key)}
      {@const on = e.width === d.w && e.height === d.h}
      <button class:on aria-pressed={on} onclick={() => ([e.width, e.height] = [d.w, d.h])}>{t(d.key, d.ja)}</button>
    {/each}
  </div>
{/if}
{@render range(t("osdEd.widthPct", "横の倍率"), e, "width", 25, 400, 1, "%", 100)}
{@render range(t("osdEd.heightPct", "縦の倍率"), e, "height", 25, 400, 1, "%", 100)}
{#if e.content.type === "text"}
  {@render range(t("osdEd.letterSpacing", "字間"), e, "letter_spacing", -8, 32, 0.5, t("osdEd.unit.dot", "ドット"), 1, t("osdEd.letterSpacing.title", "字と字の間に足す幅。16 で全角 1 字ぶん空く"))}
  {@render range(t("osdEd.lineSpacing", "行間"), e, "line_spacing", -8, 32, 0.5, t("osdEd.unit.dot", "ドット"), 1, t("osdEd.lineSpacing.title", "行と行の間に足す高さ。16 で 1 字ぶん空く"))}
{/if}
{#if e.content.type !== "image"}<ColorField label={t("osdEd.color", "色")} fallback="#ffffff" bind:value={e.color} />{/if}
<ColorField label={t("osdEd.bg", "背景")} optional bind:value={e.bg} />
{#if e.bg}{@render range(t("osdEd.bgPad", "背景の余白"), e, "bg_pad", 0, 40, 1, "px")}{/if}
<ColorField label={t("osdEd.edge", "縁取り")} optional bind:value={e.edge} />
{#if e.edge}{@render range(t("osdEd.edgeWidth", "縁の太さ"), e, "edge_width", 0, 10, 1, "px")}{/if}
<ColorField label={t("osdEd.shadow", "影")} optional fallback="#000000c0" bind:value={e.shadow} />
{#if e.shadow}{@render range(t("osdEd.shadowOffset", "影のずれ"), e, "shadow_offset", 1, 20, 1, "px")}{/if}
{@render range(t("osdEd.opacity", "不透明度"), e, "opacity", 0, 100, 1, "%", 100)}

{#if dotted}
  <h3>{t("osdEd.smoothing", "角の補間")}</h3>
  <div class="line">
    <select class="grow" bind:value={e.smoothing} aria-label={t("osdEd.smoothing", "角の補間")}>
      {#each SMOOTHINGS as s (s.value)}<option value={s.value}>{s.label || t("osdEd.smoothing.none", "なし")}</option>{/each}
    </select>
    {#if smoothing.scales.length}
      <select value={usedScale(e.smoothing, e.smoothing_scale)} aria-label={t("osdEd.scale", "倍率")} onchange={(x) => (e.smoothing_scale = Number(x.currentTarget.value))}>
        {#each smoothing.scales as s}<option value={s}>{s}×</option>{/each}
      </select>
    {/if}
  </div>
{/if}

<h3>{t("osdEd.blink", "点滅")}</h3>
<label class="check"><input type="checkbox" checked={e.blink_hz > 0} onchange={(x) => (e.blink_hz = x.currentTarget.checked ? 1 : 0)} />{t("osdEd.blinkOn", "点滅させる")}</label>
{#if e.blink_hz > 0}
  {@render range(t("osdEd.blinkHz", "速さ"), e, "blink_hz", 0.1, 10, 0.1, t("osdEd.unit.perSecond", "回/秒"))}
  {@render range(t("osdEd.blinkDuty", "見えている割合"), e, "blink_duty", 5, 95, 1, "%", 100)}
  <label class="row wide">
    <span class="name">{t("osdEd.blinkWhen", "点滅する時")}</span>
    <select bind:value={e.blink_when}>
      <option value="always">{t("osdEd.blinkWhen.always", "いつも")}</option>
      <option value="battery_low">{t("osdEd.blinkWhen.battery", "バッテリーが少ない時")}</option>
      <option value="tape_low">{t("osdEd.blinkWhen.tape", "テープが残り少ない時")}</option>
    </select>
  </label>
{/if}

<h3>{t("osdEd.scroll", "流す")}</h3>
<label class="row wide">
  <span class="name">{t("osdEd.scrollTo", "向き")}</span>
  <select bind:value={e.scroll}>
    <option value="none">{t("osdEd.scroll.none", "流さない")}</option>
    <option value="left">{t("osdEd.scroll.left", "右から左へ")}</option>
    <option value="up">{t("osdEd.scroll.up", "下から上へ")}</option>
  </select>
</label>
{#if e.scroll !== "none"}
  {@render range(t("osdEd.scrollSpeed", "速さ"), e, "scroll_speed", 1, 100, 1, t("osdEd.unit.screen", "%/秒"), 1, t("osdEd.scrollSpeed.title", "100 % なら 1 秒で画面 1 つぶん動く"))}
  <label class="check"><input type="checkbox" bind:checked={e.scroll_repeat} />{t("osdEd.scrollRepeat", "くり返す")}</label>
{/if}

<h3>{t("osdEd.position", "位置")}</h3>
{@render range(t("osdEd.w", "横"), e, "x", 0, 100, 0.1, "%")}
{@render range(t("osdEd.h", "縦"), e, "y", 0, 100, 0.1, "%")}
<label class="row wide" data-tip={t("osdEd.anchor.title", "文字数や大きさが変わっても動かない側")}>
  <span class="name">{t("osdEd.anchor", "揃え")}</span>
  <span class="line">
    <select class="grow" bind:value={e.align} aria-label={t("osdEd.align", "横の揃え")}>
      <option value="start">{t("osdEd.align.left", "左")}</option>
      <option value="center">{t("osdEd.align.center", "中央")}</option>
      <option value="end">{t("osdEd.align.right", "右")}</option>
    </select>
    <select class="grow" bind:value={e.valign} aria-label={t("osdEd.valign", "縦の揃え")}>
      <option value="start">{t("osdEd.align.top", "上")}</option>
      <option value="center">{t("osdEd.align.center", "中央")}</option>
      <option value="end">{t("osdEd.align.bottom", "下")}</option>
    </select>
  </span>
</label>

<style>
  h3 {
    margin: 16px 0 6px;
    font-size: 13px;
  }
  .row {
    display: grid;
    grid-template-columns: 104px 1fr 66px;
    align-items: center;
    gap: 6px;
    min-height: 26px;
  }
  .row.wide {
    grid-template-columns: 104px minmax(0, 1fr);
  }
  .row input,
  .row select {
    min-width: 0;
    width: 100%;
    box-sizing: border-box;
  }
  .name {
    color: var(--muted);
  }
  .val {
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .line {
    display: flex;
    gap: 6px;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .file {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    align-self: center;
  }
  .full {
    width: 100%;
    margin: 4px 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 26px;
  }
  .checks {
    display: flex;
    flex-wrap: wrap;
    gap: 0 14px;
  }
  .segments {
    display: grid;
    grid-template-columns: repeat(4, auto);
  }
  .segments button {
    padding: 5px 2px;
    font-size: 12px;
    white-space: nowrap;
    border-radius: 0;
    margin-left: -1px;
  }
  .segments button:first-child {
    border-radius: 4px 0 0 4px;
    margin-left: 0;
  }
  .segments button:last-child {
    border-radius: 0 4px 4px 0;
  }
  .segments .on {
    background: var(--accent);
    border-color: var(--accent);
    color: #0b0d12;
    font-weight: 600;
  }
  .note {
    margin: 6px 0;
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.5;
  }
  .err {
    color: var(--danger);
  }
  textarea {
    width: 100%;
    box-sizing: border-box;
    padding: 6px;
    background: #101115;
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    font: 13px/1.45 "Cascadia Mono", Consolas, "MS Gothic", monospace;
    resize: vertical;
  }
</style>
