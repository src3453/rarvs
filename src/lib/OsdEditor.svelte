<script lang="ts">
  // OSD のエディタ。アプリの上に重ねて開き、いまの映像の上で要素を選んで動かす。
  // 変更はそのまま params に入るので、映っている OSD は実際の処理を通ったもの。
  import { invoke } from "@tauri-apps/api/core";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { onMount, untrack } from "svelte";
  import { engineMessage, t } from "#lib/i18n.svelte.ts";
  import { numeric } from "#lib/numeric.ts";
  import Icon from "#lib/Icon.svelte";
  import Menu from "#lib/Menu.svelte";
  import OsdDots from "#lib/OsdDots.svelte";
  import OsdInspector from "#lib/OsdInspector.svelte";
  import {
    addGraphic, battery, cassette, element, graphicUse, meter, newGraphic, splitMarkup, templates, text, type OsdElement, type OsdParams, type OsdStage,
  } from "#lib/osd.ts";
  import type { Standard } from "#lib/params.ts";

  let {
    osd = $bindable(),
    standard,
    hd = false,
    wide = false,
    placement = "",
    aspect,
    warning = "",
    onclose,
  }: {
    osd: OsdParams;
    standard: Standard;
    /** ハイビジョン (MUSE / W-VHS) の経路 */
    hd?: boolean;
    /** 16:9 で表示する経路 (ハイビジョンと 16:9 の DVD) */
    wide?: boolean;
    /** 縦横比の違う画面への置き方。収める: 左右の帯 / 上下の帯、覆う: 上下 / 左右を切り落とす */
    placement?: "" | "pillarbox" | "letterbox" | "crop-y" | "crop-x";
    /** 画面の縦横比 (CSS の値) */
    aspect: string;
    /** 今の設定で OSD が出ない理由 */
    warning?: string;
    onclose: () => void;
  } = $props();

  type Rect = [number, number, number, number];
  type Layout = { width: number; height: number; markup: [number, number]; rects: (Rect | null)[] };

  // ---- 映像 ----
  let canvas: HTMLCanvasElement;
  export function push(px: Uint8ClampedArray<ArrayBuffer>, w: number, h: number) {
    if (!canvas) return;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    canvas.getContext("2d")!.putImageData(new ImageData(px, w, h), 0, 0);
  }

  // ---- 選択 ----
  /** 選んでいる要素の番号。"markup" はマークアップの表示、null は全体の設定 */
  let selected = $state<number | "markup" | null>(null);
  const current = $derived(typeof selected === "number" ? osd.elements[selected] : undefined);
  let drawing = $state<string | null>(null);
  const drawn = $derived(osd.graphics.findIndex((g) => g.id === drawing));

  function label(e: OsdElement): string {
    if (e.name) return e.name;
    const c = e.content;
    if (c.type === "text") return c.text.replace(/<[^<>]*>/g, "").split("\n")[0].trim() || t("osdEd.text", "文字");
    if (c.type === "graphic") return osd.graphics.find((g) => g.id === c.graphic)?.name || t("osdEd.dots", "ドット絵");
    return t("osdEd.meter", "メーター");
  }
  const STAGE_SHORT = {
    tape: ["osdEd.stage.tape", "テープの前"],
    composite: ["osdEd.stage.composite", "テープの後"],
    capture: ["osdEd.stage.capture", "取り込みの前"],
    direct: ["osdEd.stage.direct", "最後"],
  } as const;
  const stageName = (s: OsdStage) => t(STAGE_SHORT[s][0], STAGE_SHORT[s][1]);

  // ---- 枠の位置 (Rust 側で計算する) ----
  let layout = $state.raw<Layout>({ width: 754, height: 480, markup: [754, 480], rects: [] });
  let busy = false;
  let again = false;
  async function measure() {
    if (busy) {
      again = true;
      return;
    }
    busy = true;
    do {
      again = false;
      try {
        layout = await invoke<Layout>("osd_layout", { params: untrack(() => $state.snapshot(osd)), ...untrack(() => ({ standard, hd, wide })) });
      } catch (x) {
        console.error(x);
      }
    } while (again);
    busy = false;
  }

  // ---- 元に戻す ----
  let history = $state.raw<string[]>([]);
  let at = $state(0);
  let timer = 0;
  const json = $derived(JSON.stringify(osd));
  function commit() {
    clearTimeout(timer);
    if (json === history[at]) return;
    history = [...history.slice(Math.max(0, at - 99), at + 1), json];
    at = history.length - 1;
  }
  $effect(() => {
    void json;
    void [standard, hd, wide];
    measure();
    clearTimeout(timer);
    // つまみやドラッグの途中は 1 回の変更にまとめる
    timer = window.setTimeout(() => !drag && commit(), 400);
    return () => clearTimeout(timer);
  });
  function travel(d: number) {
    commit();
    const to = at + d;
    if (to < 0 || to >= history.length) return;
    at = to;
    osd = JSON.parse(history[to]);
    if (typeof selected === "number" && selected >= osd.elements.length) selected = null;
    if (selected === "markup" && !osd.markup.trim()) selected = null;
  }

  // ---- 要素の操作 ----
  function add(e: OsdElement) {
    osd.elements.push(e);
    selected = osd.elements.length - 1;
    osd.enabled = true;
  }
  const center = { x: 50, y: 50, align: "center", valign: "center" } as const;
  const ADDERS = [
    { key: "osdEd.text", ja: "文字", make: () => element({ ...center, content: text("TEXT") }) },
    { key: "osdEd.name.counter", ja: "カウンタ", make: () => element({ ...center, name: t("osdEd.name.counter", "カウンタ"), content: text("{counter}") }) },
    { key: "osdEd.add.date", ja: "日付と時刻 (テープに記録)", make: () => element({ ...center, name: t("osdEd.name.date", "日付"), stage: "tape", content: text("{MON}.{D} {Y} {ampm} {h12}:{m}") }) },
    { key: "osdEd.name.level", ja: "レベルメーター", make: () => element({ ...center, name: t("osdEd.name.level", "レベルメーター"), content: meter() }) },
    { key: "osdEd.name.remain", ja: "テープの残り", make: () => element({ ...center, name: t("osdEd.name.remain", "テープの残り"), blink_hz: 1, blink_when: "tape_low", content: text("{remain}") }) },
    {
      key: "osdEd.add.tapeBar", ja: "テープの残り (棒)",
      make: () => element({ ...center, name: t("osdEd.name.remain", "テープの残り"), content: meter({ source: "tape", length: 40, segments: 0, high_from: 1 }) }),
    },
    {
      key: "osdEd.name.battery", ja: "バッテリー",
      make: () =>
        element({
          ...center, name: t("osdEd.name.battery", "バッテリー"), size: 1, width: 1.5, height: 1.5, edge_width: 0, blink_hz: 1, blink_when: "battery_low",
          content: graphicUse(addGraphic(osd.graphics, battery(t("osdEd.name.battery", "バッテリー"))), { drive: "battery" }),
        }),
    },
    {
      key: "osdEd.graphic.cassette", ja: "カセットの絵",
      make: () =>
        element({
          ...center, name: t("osdEd.name.tapeIcon", "テープ"), size: 1, width: 1.5, height: 1.5, edge_width: 0,
          content: graphicUse(addGraphic(osd.graphics, cassette(t("osdEd.name.tapeIcon", "テープ")))),
        }),
    },
    {
      key: "osdEd.add.draw", ja: "ドット絵を描く",
      make: () => {
        const id = addGraphic(osd.graphics, newGraphic(t("osdEd.name.graphic", "ドット絵")));
        drawing = id;
        return element({ ...center, name: t("osdEd.name.graphic", "ドット絵"), edge_width: 0, content: graphicUse(id) });
      },
    },
  ] as { key: string; ja: string; make: () => OsdElement }[];

  function duplicate() {
    if (!current) return;
    const e = $state.snapshot(current) as OsdElement;
    add({ ...e, x: Math.min(100, e.x + 2), y: Math.min(100, e.y + 2) });
  }
  function remove() {
    if (selected === "markup") osd.markup = "";
    else if (typeof selected === "number") osd.elements.splice(selected, 1);
    selected = null;
  }
  function reorder(d: number) {
    if (typeof selected !== "number") return;
    const to = selected + d;
    if (to < 0 || to >= osd.elements.length) return;
    const [e] = osd.elements.splice(selected, 1);
    osd.elements.splice(to, 0, e);
    selected = to;
  }
  function split() {
    osd.elements.unshift(...splitMarkup($state.snapshot(osd) as OsdParams, ...layout.markup));
    osd.markup = "";
    selected = null;
  }
  function useTemplate(i: number) {
    const made = templates(t)[i].build();
    osd.elements = made.elements;
    // 使っていた絵は残す。同じ id のものは作り直さず、別の id で足す
    const ids = new Map(made.graphics.map((g) => [g.id, addGraphic(osd.graphics, g)]));
    for (const e of osd.elements) if (e.content.type === "graphic") e.content.graphic = ids.get(e.content.graphic) ?? e.content.graphic;
    osd.markup = "";
    osd.enabled = true;
    selected = null;
    drawing = null;
  }

  // ---- ファイル ----
  let message = $state("");
  const filters = [{ name: "JSON", extensions: ["json"] }];
  async function saveFile() {
    message = "";
    try {
      const path = await save({ defaultPath: "osd.json", filters });
      if (path) await invoke("save_osd", { path, osd: $state.snapshot(osd) });
    } catch (x) {
      message = String(x);
    }
  }
  async function loadFile() {
    message = "";
    try {
      const path = await open({ filters });
      if (typeof path !== "string") return;
      osd = await invoke<OsdParams>("load_osd", { path });
      selected = null;
      drawing = null;
    } catch (x) {
      message = String(x);
    }
  }

  // ---- 画面の上での操作 ----
  let area: HTMLDivElement;
  type Drag = { kind: "move" | "size"; x: number; y: number; from: { x: number; y: number; size: number }; rect: Rect };
  let drag = $state.raw<Drag | null>(null);
  /** 揃った線 [%] */
  let guides = $state.raw<{ x: number | null; y: number | null }>({ x: null, y: null });

  const box = (r: Rect) =>
    `left:${(r[0] / layout.width) * 100}%;top:${(r[1] / layout.height) * 100}%;width:${((r[2] - r[0]) / layout.width) * 100}%;height:${((r[3] - r[1]) / layout.height) * 100}%`;
  const rect = $derived(typeof selected === "number" ? layout.rects[selected] : null);

  /** ポインタの位置 [方式の画素] */
  function point(e: PointerEvent): [number, number] {
    const r = area.getBoundingClientRect();
    return [((e.clientX - r.left) / r.width) * layout.width, ((e.clientY - r.top) / r.height) * layout.height];
  }
  function hit(x: number, y: number): number | null {
    const near = 6;
    // 手前の要素から。選んでいる要素に重なっていればそれを優先する
    const inside = osd.elements.flatMap((e, i) => {
      const r = layout.rects[i];
      return e.enabled && r && x >= r[0] - near && x <= r[2] + near && y >= r[1] - near && y <= r[3] + near ? [i] : [];
    });
    return typeof selected === "number" && inside.includes(selected) ? selected : (inside.at(-1) ?? null);
  }
  function down(ev: PointerEvent, kind: Drag["kind"]) {
    if (ev.button !== 0) return;
    ev.stopPropagation();
    const [x, y] = point(ev);
    if (kind === "move") selected = hit(x, y);
    const e = typeof selected === "number" ? osd.elements[selected] : undefined;
    const r = typeof selected === "number" ? layout.rects[selected] : null;
    if (!e || !r) return;
    if (drawing && !(e.content.type === "graphic" && e.content.graphic === drawing)) drawing = null;
    area.setPointerCapture(ev.pointerId);
    drag = { kind, x, y, from: { x: e.x, y: e.y, size: e.size }, rect: r };
  }
  /** `edges` (左・中央・右など) のどれかが `lines` に近ければ、そこへ寄せるずれと線 */
  function snap(edges: number[], lines: number[], reach: number) {
    let best = { d: reach, by: 0, line: null as number | null };
    for (const e of edges) for (const l of lines) if (Math.abs(l - e) < best.d) best = { d: Math.abs(l - e), by: l - e, line: l };
    return best;
  }
  function moved(ev: PointerEvent) {
    const e = current;
    if (!drag || !e) return;
    const [x, y] = point(ev);
    const [w, h] = [layout.width, layout.height];
    const [l, tp, r, b] = drag.rect;
    if (drag.kind === "size") {
      // 基準点から離れた割合だけ大きくする
      const ax = e.align === "end" ? r : e.align === "center" ? (l + r) / 2 : l;
      const ay = e.valign === "end" ? b : e.valign === "center" ? (tp + b) / 2 : tp;
      const far = (px: number, py: number) => Math.hypot(px - ax, py - ay);
      const ratio = far(x, y) / Math.max(1, far(drag.x, drag.y));
      e.size = Math.min(8, Math.max(1, Math.round(drag.from.size * ratio)));
      return;
    }
    let [dx, dy] = [x - drag.x, y - drag.y];
    guides = { x: null, y: null };
    if (!ev.altKey) {
      // 画面の中央・安全域 (上下左右 10 %) と、ほかの要素の端に寄せる
      const others = layout.rects.filter((o, i): o is Rect => !!o && i !== selected && osd.elements[i]?.enabled);
      const pad = (e.bg ? e.bg_pad : 0);
      const sx = snap([l + pad + dx, (l + r) / 2 + dx, r - pad + dx], [w * 0.1, w / 2, w * 0.9, ...others.flatMap((o) => [o[0], o[2]])], 5);
      const sy = snap([tp + pad + dy, (tp + b) / 2 + dy, b - pad + dy], [h * 0.1, h / 2, h * 0.9, ...others.flatMap((o) => [o[1], o[3]])], 5);
      dx += sx.by;
      dy += sy.by;
      guides = { x: sx.line === null ? null : (sx.line / w) * 100, y: sy.line === null ? null : (sy.line / h) * 100 };
    }
    const round = (v: number) => Math.round(Math.min(100, Math.max(0, v)) * 100) / 100;
    e.x = round(drag.from.x + (dx / w) * 100);
    e.y = round(drag.from.y + (dy / h) * 100);
  }
  function up() {
    if (!drag) return;
    drag = null;
    guides = { x: null, y: null };
    commit();
  }

  let root: HTMLDivElement;
  function onKey(ev: KeyboardEvent) {
    const el = ev.target as HTMLElement | null;
    const typing = !!el?.closest?.("textarea, select, input:not([type='checkbox']):not([type='range']):not([type='color'])");
    const key = ev.key.toLowerCase();
    if (ev.key === "Escape") {
      if (root.querySelector(".menu .pop") || document.getElementById("numeric-edit")) return;
      if (drawing) drawing = null;
      else if (selected !== null) selected = null;
      else onclose();
    } else if (typing) return;
    else if ((ev.ctrlKey || ev.metaKey) && key === "z") travel(ev.shiftKey ? 1 : -1);
    else if ((ev.ctrlKey || ev.metaKey) && key === "y") travel(1);
    else if ((ev.ctrlKey || ev.metaKey) && key === "d") duplicate();
    else if (ev.key === "Delete" && !drawing) remove();
    else if (ev.key.startsWith("Arrow") && current && !el?.closest?.("input")) {
      const step = ev.shiftKey ? 10 : 1;
      const dx = ev.key === "ArrowLeft" ? -step : ev.key === "ArrowRight" ? step : 0;
      const dy = ev.key === "ArrowUp" ? -step : ev.key === "ArrowDown" ? step : 0;
      current.x = Math.min(100, Math.max(0, current.x + (dx / layout.width) * 100));
      current.y = Math.min(100, Math.max(0, current.y + (dy / layout.height) * 100));
    } else return;
    ev.preventDefault();
  }

  onMount(() => {
    history = [JSON.stringify(osd)];
    root.focus();
  });
</script>

<svelte:window onkeydown={onKey} />

{#snippet range(name: string, o: Record<string, any>, key: string, min: number, max: number, step: number, unit = "", scale = 1)}
  <label class="row">
    <span class="name">{name}</span>
    <input type="range" use:numeric min={min} max={max} {step} value={o[key] * scale} oninput={(x) => (o[key] = Number(x.currentTarget.value) / scale)} />
    <span class="val">{Number((o[key] * scale).toFixed(1))}{unit ? ` ${unit}` : ""}</span>
  </label>
{/snippet}

<div class="editor" role="dialog" aria-modal="true" aria-label={t("osdEd.title", "OSD エディタ")} tabindex="-1" bind:this={root}>
  <header>
    <h2>{t("osdEd.title", "OSD エディタ")}</h2>
    <Menu label={t("osdEd.add", "追加")}>
      {#snippet children(close)}
        {#each ADDERS as a (a.key)}
          <button class="item" onclick={() => { close(); add(a.make()); }}>{t(a.key, a.ja)}</button>
        {/each}
      {/snippet}
    </Menu>
    <Menu label={t("osdEd.templates", "テンプレート")} title={t("osdEd.templates.title", "今の要素と置き換える (元に戻せる)")}>
      {#snippet children(close)}
        {#each templates(t) as x, i (x.key)}
          <button class="item" onclick={() => { close(); useTemplate(i); }}>{t(x.key, x.ja)}</button>
        {/each}
      {/snippet}
    </Menu>
    <button onclick={() => travel(-1)} disabled={at === 0 && json === history[at]} data-tip="Ctrl+Z">{t("osdEd.undo", "元に戻す")}</button>
    <button onclick={() => travel(1)} disabled={at >= history.length - 1} data-tip="Ctrl+Y">{t("osdEd.redo", "やり直す")}</button>
    <span class="grow"></span>
    {#if message}<span class="err">{engineMessage(message)}</span>{/if}
    <label class="check"><input type="checkbox" bind:checked={osd.enabled} />{t("osdEd.enabled", "OSD を表示")}</label>
    <button onclick={loadFile}>{t("osdEd.load", "読み込む…")}</button>
    <button onclick={saveFile}>{t("osdEd.save", "保存…")}</button>
    <button class="primary" onclick={onclose}>{t("osdEd.close", "閉じる")}</button>
  </header>

  <nav aria-label={t("osdEd.elements", "要素")}>
    <button class="global" class:on={selected === null} onclick={() => (selected = null)}>{t("osdEd.global", "全体の設定")}</button>
    <div class="list">
      <!-- 手前にあるものを上に並べる -->
      {#each osd.elements.map((e, i) => ({ e, i })).reverse() as { e, i } (i)}
        <div class="item-row" class:on={selected === i} class:off={!e.enabled}>
          <input type="checkbox" bind:checked={osd.elements[i].enabled} aria-label={t("osdEd.show", "{name}を表示", { name: label(e) })} />
          <button onclick={() => (selected = i)}>
            <span class="title">{label(e)}</span>
            <span class="stage">{stageName(e.stage)}</span>
          </button>
        </div>
      {/each}
      {#if osd.markup.trim()}
        <div class="item-row" class:on={selected === "markup"}>
          <span></span>
          <button onclick={() => (selected = "markup")}>
            <span class="title">{t("osdEd.markup", "マークアップ")}</span>
            <span class="stage">{stageName(osd.mode)}</span>
          </button>
        </div>
      {/if}
      {#if !osd.elements.length && !osd.markup.trim()}
        <p class="note">{t("osdEd.empty", "「追加」か「テンプレート」から始める。")}</p>
      {/if}
    </div>
    <div class="ops">
      <button disabled={typeof selected !== "number" || selected >= osd.elements.length - 1} onclick={() => reorder(1)}>{t("osdEd.forward", "手前へ")}</button>
      <button disabled={typeof selected !== "number" || selected === 0} onclick={() => reorder(-1)}>{t("osdEd.backward", "奥へ")}</button>
      <button disabled={!current} onclick={duplicate} data-tip="Ctrl+D">{t("osdEd.duplicate", "複製")}</button>
      <button disabled={selected === null} onclick={remove} data-tip="Delete">{t("osdEd.remove", "削除")}</button>
    </div>
  </nav>

  <section class="work" class:drawing={drawn >= 0}>
    <div class="screen">
      <div class="view" style:--ar={aspect}>
        <canvas bind:this={canvas} width="754" height="480"></canvas>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="area"
          data-placement={placement}
          class:grab={drag?.kind === "move"}
          bind:this={area}
          onpointerdown={(e) => down(e, "move")}
          onpointermove={moved}
          onpointerup={up}
          onpointercancel={up}
        >
          {#each layout.rects as r, i}
            {#if r && i !== selected && osd.elements[i]?.enabled}<div class="frame" style={box(r)}></div>{/if}
          {/each}
          {#if guides.x !== null}<div class="guide v" style:left="{guides.x}%"></div>{/if}
          {#if guides.y !== null}<div class="guide h" style:top="{guides.y}%"></div>{/if}
          {#if rect && current}
            <div class="frame selected" style={box(rect)}>
              <div
                class="handle"
                class:left={current.align === "end"}
                class:top={current.valign === "end"}
                onpointerdown={(e) => down(e, "size")}
                data-tip={t("osdEd.resize", "ドラッグで大きさを変える")}
              ></div>
            </div>
          {/if}
        </div>
      </div>
      {#if warning}<p class="warning">{warning}</p>{/if}
    </div>
    {#if drawn >= 0}
      {@const user = current?.content.type === "graphic" && current.content.graphic === drawing ? current : undefined}
      {#key drawing}
        <OsdDots bind:graphic={osd.graphics[drawn]} fg={user?.color ?? "#ffffff"} edge={user?.edge ?? "#000000"} onclose={() => (drawing = null)} />
      {/key}
    {/if}
  </section>

  <aside>
    {#if typeof selected === "number" && current}
      {#key selected}
        <OsdInspector bind:e={osd.elements[selected]} bind:osd onedit={(id) => (drawing = id)} />
      {/key}
    {:else if selected === "markup"}
      <h3>{t("osdEd.markup", "マークアップ")}</h3>
      <p class="note">{t("osdEd.markup.note", "以前の書式の OSD。要素に分けると、画面の上で動かしたり、1 つずつ属性を変えたりできる。")}</p>
      <button class="primary" onclick={split}>{t("osdEd.split", "要素に分ける")}</button>
      <textarea rows="10" spellcheck="false" bind:value={osd.markup} aria-label={t("osdEd.markup", "マークアップ")}></textarea>
    {:else}
      <h3>{t("osdEd.global", "全体の設定")}</h3>
      {@render range(t("osdEd.opacity", "不透明度"), osd, "opacity", 0, 100, 1, "%", 100)}
      <label class="row wide">
        <span class="name">{t("osdEd.start", "始まりの日時")}</span>
        <input type="text" bind:value={osd.start_datetime} placeholder="1995-08-12 14:30:00" />
      </label>
      <h3>{t("osdEd.simTape", "テープ")}</h3>
      {@render range(t("osdEd.tapeMinutes", "長さ"), osd.sim, "tape_minutes", 5, 480, 5, t("osdEd.unit.min", "分"))}
      {@render range(t("osdEd.tapeUsed", "使った分"), osd.sim, "tape_used", 0, osd.sim.tape_minutes, 0.5, t("osdEd.unit.min", "分"))}
      {@render range(t("osdEd.tapeLow", "残りわずか"), osd.sim, "tape_low", 0, 60, 0.5, t("osdEd.unit.min", "分"))}
      <h3>{t("osdEd.simBattery", "バッテリー")}</h3>
      {@render range(t("osdEd.batteryStart", "始めの残り"), osd.sim, "battery_start", 0, 100, 1, "%")}
      {@render range(t("osdEd.batteryMinutes", "空になるまで"), osd.sim, "battery_minutes", 1, 600, 1, t("osdEd.unit.min", "分"))}
      {@render range(t("osdEd.batteryLow", "残りわずか"), osd.sim, "battery_low", 0, 100, 1, "%")}
      <h3>{t("osdEd.simRate", "減る速さ")}</h3>
      {@render range(t("osdEd.rate", "倍率"), osd.sim, "rate", 0, 600, 1, "×")}
      <p class="note">{t("osdEd.rate.note", "テープとバッテリーが減る速さ。60 倍なら 1 秒で 1 分ぶん減る。")}</p>
    {/if}
  </aside>
</div>

<style>
  .editor {
    position: fixed;
    inset: 12px;
    z-index: 100;
    display: grid;
    grid-template: auto minmax(0, 1fr) / 210px minmax(0, 1fr) 320px;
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
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--line);
  }
  h2 {
    margin: 0 10px 0 0;
    font-size: 15px;
  }
  h3 {
    margin: 16px 0 6px;
    font-size: 13px;
  }
  aside > h3:first-child {
    margin-top: 0;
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
  .check {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-right: 8px;
  }
  .item {
    text-align: left;
    background: none;
    border-color: transparent;
  }
  nav {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line);
  }
  nav .global {
    margin: 8px 8px 4px;
    text-align: left;
    background: none;
    border-color: transparent;
  }
  nav .global.on,
  .item-row.on {
    background: #2a3b52;
  }
  .list {
    flex: 1;
    overflow-y: auto;
    padding: 0 8px;
  }
  .item-row {
    display: grid;
    grid-template-columns: 20px minmax(0, 1fr);
    align-items: center;
    padding-left: 4px;
    border-radius: 4px;
  }
  .item-row button {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 5px 6px;
    border: none;
    background: none;
    text-align: left;
  }
  .item-row.off .title {
    color: #6a6f7b;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stage {
    color: var(--muted);
    font-size: 11px;
  }
  .ops {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    padding: 8px;
    border-top: 1px solid var(--line);
  }
  .work {
    display: grid;
    grid-template-rows: minmax(0, 1fr);
    min-width: 0;
    min-height: 0;
  }
  .work.drawing {
    grid-template-rows: minmax(0, 1fr) minmax(260px, 45%);
  }
  .screen {
    position: relative;
    container-type: size;
    display: flex;
    align-items: center;
    justify-content: center;
    background: #000;
    overflow: hidden;
  }
  .view {
    --ar: 4 / 3;
    position: relative;
    aspect-ratio: var(--ar);
    width: min(100cqw, 100cqh * (var(--ar)));
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
  .area {
    position: absolute;
    inset: 0;
    touch-action: none;
  }
  .area[data-placement="pillarbox"] {
    inset: 0 12.5%;
  }
  .area[data-placement="letterbox"] {
    inset: 12.5% 0;
  }
  .area[data-placement="crop-y"] {
    inset: -16.667% 0;
  }
  .area[data-placement="crop-x"] {
    inset: 0 -16.667%;
  }
  .area.grab {
    cursor: grabbing;
  }
  .frame {
    position: absolute;
    pointer-events: none;
    outline: 1px dashed #ffffff59;
    outline-offset: 2px;
  }
  .frame.selected {
    pointer-events: auto;
    cursor: move;
    outline: 1.5px solid var(--accent);
  }
  .handle {
    position: absolute;
    right: -9px;
    bottom: -9px;
    width: 12px;
    height: 12px;
    background: var(--accent);
    border: 1px solid #0b0d12;
    cursor: nwse-resize;
  }
  .handle.left {
    right: auto;
    left: -9px;
    cursor: nesw-resize;
  }
  .handle.top {
    bottom: auto;
    top: -9px;
    cursor: nesw-resize;
  }
  .handle.left.top {
    cursor: nwse-resize;
  }
  .guide {
    position: absolute;
    background: #ff4fa3;
    pointer-events: none;
  }
  .guide.v {
    top: 0;
    bottom: 0;
    width: 1px;
  }
  .guide.h {
    left: 0;
    right: 0;
    height: 1px;
  }
  .warning {
    position: absolute;
    bottom: 8px;
    max-width: 80%;
    margin: 0;
    padding: 6px 12px;
    border-radius: 4px;
    background: #000c;
    color: #ffc65a;
  }
  aside {
    overflow-y: auto;
    padding: 12px 12px 24px;
    border-left: 1px solid var(--line);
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
  .row input {
    width: 100%;
    min-width: 0;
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
    margin-top: 10px;
    padding: 6px;
    background: #101115;
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    font: 12px/1.45 "Cascadia Mono", Consolas, "MS Gothic", monospace;
  }
</style>
