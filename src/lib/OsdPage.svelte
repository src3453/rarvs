<script lang="ts">
  // 選んだ OSD のページの、出す条件と出し方
  import { t } from "#lib/i18n.svelte.ts";
  import { numeric } from "#lib/numeric.ts";
  import { TRANSITIONS, TRANSPORTS, type OsdPage, type OsdTransition, type OsdTransport } from "#lib/osd.ts";

  let { page = $bindable(), ids, onrename }: { page: OsdPage; ids: string[]; onrename: (id: string) => void } = $props();

  function toggle(v: OsdTransport) {
    const list = page.when.transport;
    page.when.transport = list.includes(v) ? list.filter((x) => x !== v) : [...list, v];
  }
  const always = $derived(
    !page.when.manual && !page.when.transport.length && page.when.recording === null && !page.when.tracking && !page.when.tape_low && !page.when.battery_low
      && page.when.from === null && page.when.to === null,
  );

  let idError = $state("");
  function rename(input: HTMLInputElement) {
    const id = input.value.trim();
    idError = "";
    if (id === page.id) return;
    if (!id) idError = t("osdEd.pageId.empty", "空にはできない");
    else if (ids.includes(id)) idError = t("osdEd.pageId.used", "ほかのページが使っている");
    else return onrename(id);
    input.value = page.id;
  }

  /** "1:23.5" か秒数。空なら null */
  function parseTime(s: string): number | null | undefined {
    if (!s.trim()) return null;
    const parts = s.trim().split(":").map(Number);
    if (parts.length > 3 || parts.some((n) => !Number.isFinite(n) || n < 0)) return undefined;
    return parts.reduce((a, n) => a * 60 + n, 0);
  }
  function showTime(v: number | null): string {
    if (v === null) return "";
    const s = Math.round((v % 60) * 100) / 100;
    return `${Math.floor(v / 60)}:${s < 10 ? "0" : ""}${s}`;
  }
  function setTime(key: "from" | "to", input: HTMLInputElement) {
    const v = parseTime(input.value);
    if (v !== undefined) page.when[key] = v;
    input.value = showTime(page.when[key]);
  }
</script>

{#snippet seconds(name: string, o: Record<string, any>, key: string, max: number, zero = "", tip = "")}
  <label class="row" data-tip={tip}>
    <span class="name">{name}</span>
    <input type="range" use:numeric min={0} {max} step={0.1} value={o[key]} oninput={(x) => (o[key] = Number(x.currentTarget.value))} />
    <span class="val">{o[key] === 0 && zero ? zero : `${o[key].toFixed(1)} ${t("osdEd.unit.sec", "秒")}`}</span>
  </label>
{/snippet}
{#snippet transition(name: string, o: OsdTransition)}
  <label class="row wide">
    <span class="name">{name}</span>
    <select bind:value={o.kind}>
      {#each TRANSITIONS as x (x.value)}<option value={x.value}>{t(x.key, x.ja)}</option>{/each}
    </select>
  </label>
  {#if o.kind !== "cut"}{@render seconds(t("osdEd.transitionTime", "かける時間"), o, "seconds", 5)}{/if}
{/snippet}

<label class="row wide">
  <span class="name">{t("osdEd.elementName", "名前")}</span>
  <input type="text" bind:value={page.name} />
</label>

<h3>{t("osdEd.when", "出す時")}</h3>
<label class="check">
  <input type="checkbox" bind:checked={page.when.manual} />{t("osdEd.when.manual", "ボタンかスクリプトで出す")}
</label>
{#if !page.when.manual}
  <div class="chips" role="group" aria-label={t("osdEd.when.transport", "デッキの動作")}>
    {#each TRANSPORTS as x (x.value)}
      {@const on = page.when.transport.includes(x.value)}
      <button class:on aria-pressed={on} onclick={() => toggle(x.value)}>{t(x.key, x.ja)}</button>
    {/each}
  </div>
  <p class="note">
    {always
      ? t("osdEd.when.always", "条件がないので、いつも出る。")
      : t("osdEd.when.note", "動作は、選んだもののどれかで当てはまる。ほかの条件も指定すると、すべて揃った時だけ出る。")}
  </p>
  <label class="row wide">
    <span class="name">{t("osdEd.when.recording", "録画")}</span>
    <select value={String(page.when.recording)} onchange={(x) => (page.when.recording = x.currentTarget.value === "null" ? null : x.currentTarget.value === "true")}>
      <option value="null">{t("osdEd.when.any", "問わない")}</option>
      <option value="true">{t("osdEd.when.recordingOn", "録画中")}</option>
      <option value="false">{t("osdEd.when.recordingOff", "録画していない時")}</option>
    </select>
  </label>
  <div class="row wide" data-tip={t("osdEd.when.time.title", "映像の頭からの時間。1:23.5 か秒数で書く。空なら問わない")}>
    <span class="name">{t("osdEd.when.time", "映像の時間")}</span>
    <span class="line">
      <input type="text" value={showTime(page.when.from)} placeholder="0:00" aria-label={t("osdEd.when.from", "始まり")} onchange={(x) => setTime("from", x.currentTarget)} />
      <span>–</span>
      <input type="text" value={showTime(page.when.to)} placeholder={t("osdEd.when.end", "最後")} aria-label={t("osdEd.when.to", "終わり")} onchange={(x) => setTime("to", x.currentTarget)} />
    </span>
  </div>
  <label class="check"><input type="checkbox" bind:checked={page.when.tracking} />{t("osdEd.when.tracking", "自動トラッキング中")}</label>
  <label class="check"><input type="checkbox" bind:checked={page.when.tape_low} />{t("osdEd.blinkWhen.tape", "テープが残り少ない時")}</label>
  <label class="check"><input type="checkbox" bind:checked={page.when.battery_low} />{t("osdEd.blinkWhen.battery", "バッテリーが少ない時")}</label>
{/if}

<h3>{t("osdEd.timing", "時間")}</h3>
{@render seconds(t("osdEd.delay", "出るまで"), page, "delay", 30, t("osdEd.delay.none", "すぐ"))}
{@render seconds(t("osdEd.hold", "出している長さ"), page, "hold", 60, t("osdEd.hold.none", "ずっと"), t("osdEd.hold.title", "過ぎると消える。デッキの動作で出すページは、動作が変わるたびに出し直す"))}

<h3>{t("osdEd.transition", "切り替え")}</h3>
{@render transition(t("osdEd.enter", "出し方"), page.enter)}
{@render transition(t("osdEd.leave", "消し方"), page.leave)}
<label class="row wide" data-tip={t("osdEd.group.title", "同じ組のページは同時に 1 つしか出ない。条件が重なったら、一覧で上にあるものが出る")}>
  <span class="name">{t("osdEd.group", "組")}</span>
  <select bind:value={page.group}>
    <option value={0}>{t("osdEd.group.none", "なし (ほかのページと重ねる)")}</option>
    {#each [1, 2, 3, 4] as g}<option value={g}>{g}</option>{/each}
  </select>
</label>

<h3>{t("osdEd.pageId", "スクリプトでの名前")}</h3>
<input class="full" type="text" spellcheck="false" value={page.id} aria-label={t("osdEd.pageId", "スクリプトでの名前")} onchange={(x) => rename(x.currentTarget)} />
<p class="note" class:err={idError}>{idError || t("osdEd.pageId.note", `show("{id}") のように書いて、このページを指す。`, { id: page.id })}</p>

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
  .row select,
  .full {
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .name {
    color: var(--muted);
  }
  .val {
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 26px;
  }
  .chips {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
    margin-top: 4px;
  }
  .chips button {
    padding: 4px 2px;
    font-size: 12px;
  }
  .chips .on {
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
</style>
