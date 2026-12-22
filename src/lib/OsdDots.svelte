<script lang="ts">
  // ドット絵を 1 ドットずつ描く。変更はそのまま graphic に入るので、プレビューにもすぐ出る
  import { t } from "#lib/i18n.svelte.ts";
  import Icon from "#lib/Icon.svelte";
  import {
    CLEAR, MAX_COLORS, MAX_GRAPHIC, blankFrame, dotAt, dropColor, fitFrame, lineDots, regionDots, shiftFrame, withDots, type OsdGraphic,
  } from "#lib/osd.ts";

  let {
    graphic = $bindable(),
    fg,
    edge,
    onclose,
  }: { graphic: OsdGraphic; fg: string; edge: string; onclose: () => void } = $props();

  type Tool = "pen" | "erase" | "line" | "fill";
  const TOOLS: { id: Tool; key: string; ja: string }[] = [
    { id: "pen", key: "osdEd.tool.pen", ja: "ペン" },
    { id: "erase", key: "osdEd.tool.erase", ja: "消しゴム" },
    { id: "line", key: "osdEd.tool.line", ja: "直線" },
    { id: "fill", key: "osdEd.tool.fill", ja: "塗りつぶし" },
  ];
  let tool = $state<Tool>("pen");
  let color = $state(0);
  let at = $state(0);
  const index = $derived(Math.min(at, graphic.frames.length - 1));
  const frame = $derived(fitFrame(graphic.frames[index] ?? [], graphic.width, graphic.height));
  const ink = $derived(Math.min(color, graphic.palette.length - 1));

  /** 描いている線 (離すまでの下書き) */
  let stroke = $state<{ from: [number, number]; last: [number, number]; ch: string; line: boolean } | null>(null);
  const draft = $derived(stroke?.line ? withDots(frame, lineDots(...stroke.from, ...stroke.last), stroke.ch) : frame);

  const css = (c: string) => (c === "fg" ? fg : c === "edge" ? edge || "#000000" : c) || "transparent";

  function put(next: string[]) {
    graphic.frames[index] = next;
  }

  function cell(e: PointerEvent): [number, number] {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return [
      Math.floor(((e.clientX - r.left) / r.width) * graphic.width),
      Math.floor(((e.clientY - r.top) / r.height) * graphic.height),
    ];
  }

  function down(e: PointerEvent) {
    if (e.button !== 0 && e.button !== 2) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    const p = cell(e);
    // 右ボタンは消しゴム、Alt はスポイト
    if (e.altKey) {
      const c = dotAt(frame, ...p);
      if (c !== CLEAR) color = parseInt(c, 36);
      return;
    }
    const ch = e.button === 2 || tool === "erase" ? CLEAR : ink.toString(36);
    if (tool === "fill") return put(withDots(frame, regionDots(frame, ...p), ch));
    stroke = { from: p, last: p, ch, line: tool === "line" };
    if (!stroke.line) put(withDots(frame, [p], ch));
  }
  function move(e: PointerEvent) {
    if (!stroke) return;
    const p = cell(e);
    if (!stroke.line) put(withDots(frame, lineDots(...stroke.last, ...p), stroke.ch));
    stroke.last = p;
  }
  function up() {
    if (stroke?.line) put(draft);
    stroke = null;
  }

  function resize(key: "width" | "height", v: number) {
    if (!Number.isFinite(v)) return;
    graphic[key] = Math.min(MAX_GRAPHIC, Math.max(1, Math.round(v)));
    graphic.frames = graphic.frames.map((f) => fitFrame(f, graphic.width, graphic.height));
  }

  function addFrame() {
    graphic.frames.splice(index + 1, 0, [...frame]);
    at = index + 1;
  }
  function removeFrame() {
    if (graphic.frames.length > 1) graphic.frames.splice(index, 1);
    else put(blankFrame(graphic.width, graphic.height));
    at = Math.max(0, index - 1);
  }
  function moveFrame(d: number) {
    const to = index + d;
    if (to < 0 || to >= graphic.frames.length) return;
    const [f] = graphic.frames.splice(index, 1);
    graphic.frames.splice(to, 0, f);
    at = to;
  }
  function addColor() {
    graphic.palette.push("#ff4040");
    color = graphic.palette.length - 1;
  }
  function removeColor() {
    dropColor(graphic, ink);
    color = Math.max(0, ink - 1);
  }
  const hex6 = (c: string) => (/^#[0-9a-f]{6}/i.test(c) ? c.slice(0, 7) : "#ffffff");

  /** 絵を canvas に描く */
  function paint(node: HTMLCanvasElement, arg: { rows: string[]; palette: string[] }) {
    const draw = ({ rows, palette }: typeof arg) => {
      const w = rows[0]?.length || 1;
      node.width = w;
      node.height = rows.length || 1;
      const ctx = node.getContext("2d")!;
      rows.forEach((r, y) =>
        [...r].forEach((c, x) => {
          if (c === CLEAR || palette[parseInt(c, 36)] === undefined) return;
          ctx.fillStyle = palette[parseInt(c, 36)];
          ctx.fillRect(x, y, 1, 1);
        }),
      );
    };
    draw(arg);
    return { update: draw };
  }
  const colors = $derived(graphic.palette.map(css));
</script>

<section class="dots" aria-label={t("osdEd.dots", "ドット絵")}>
  <div class="bar">
    <input type="text" bind:value={graphic.name} aria-label={t("osdEd.graphicName", "ドット絵の名前")} />
    <label>{t("osdEd.w", "横")} <input type="number" min="1" max={MAX_GRAPHIC} value={graphic.width} onchange={(e) => resize("width", e.currentTarget.valueAsNumber)} /></label>
    <label>{t("osdEd.h", "縦")} <input type="number" min="1" max={MAX_GRAPHIC} value={graphic.height} onchange={(e) => resize("height", e.currentTarget.valueAsNumber)} /></label>
    <span class="grow"></span>
    <button onclick={onclose}>{t("osdEd.dotsDone", "描き終える")}</button>
  </div>
  <div class="body">
    <div class="side">
      <div class="tools" role="group" aria-label={t("osdEd.tools", "道具")}>
        {#each TOOLS as x (x.id)}
          <button class:on={tool === x.id} aria-pressed={tool === x.id} onclick={() => (tool = x.id)}>{t(x.key, x.ja)}</button>
        {/each}
      </div>
      <div class="palette">
        {#each graphic.palette as c, i}
          <button
            class="swatch"
            class:on={ink === i}
            aria-pressed={ink === i}
            style:--c={css(c)}
            aria-label={c === "fg" ? t("osdEd.fg", "要素の色") : c === "edge" ? t("osdEd.edgeColor", "縁取りの色") : c}
            data-tip={c === "fg" ? t("osdEd.fg", "要素の色") : c === "edge" ? t("osdEd.edgeColor", "縁取りの色") : c}
            onclick={() => {
              color = i;
              if (tool === "erase") tool = "pen";
            }}
          ></button>
        {/each}
        <button class="small" disabled={graphic.palette.length >= MAX_COLORS} onclick={addColor}>{t("osdEd.addColor", "色を追加")}</button>
      </div>
      {#if graphic.palette[ink] !== undefined}
        <div class="line">
          <select
            aria-label={t("osdEd.colorKind", "色の決め方")}
            value={["fg", "edge"].includes(graphic.palette[ink]) ? graphic.palette[ink] : "own"}
            onchange={(e) => (graphic.palette[ink] = e.currentTarget.value === "own" ? hex6(css(graphic.palette[ink])) : e.currentTarget.value)}
          >
            <option value="fg">{t("osdEd.fg", "要素の色")}</option>
            <option value="edge">{t("osdEd.edgeColor", "縁取りの色")}</option>
            <option value="own">{t("osdEd.ownColor", "決まった色")}</option>
          </select>
          {#if !["fg", "edge"].includes(graphic.palette[ink])}
            <input type="color" value={hex6(graphic.palette[ink])} aria-label={t("osdEd.ownColor", "決まった色")} oninput={(e) => (graphic.palette[ink] = e.currentTarget.value)} />
          {/if}
          <button class="small" disabled={graphic.palette.length < 2} onclick={removeColor}>{t("osdEd.removeColor", "色を削除")}</button>
        </div>
      {/if}
      <div class="line">
        <button class="small" onclick={() => put(shiftFrame(frame, -1, 0))} aria-label={t("osdEd.left", "左へずらす")} data-tip={t("osdEd.left", "左へずらす")}>←</button>
        <button class="small" onclick={() => put(shiftFrame(frame, 1, 0))} aria-label={t("osdEd.right", "右へずらす")} data-tip={t("osdEd.right", "右へずらす")}>→</button>
        <button class="small" onclick={() => put(shiftFrame(frame, 0, -1))} aria-label={t("osdEd.up", "上へずらす")} data-tip={t("osdEd.up", "上へずらす")}>↑</button>
        <button class="small" onclick={() => put(shiftFrame(frame, 0, 1))} aria-label={t("osdEd.down", "下へずらす")} data-tip={t("osdEd.down", "下へずらす")}>↓</button>
        <button class="small" onclick={() => put(frame.map((r) => [...r].reverse().join("")))}>{t("osdEd.flipH", "左右反転")}</button>
        <button class="small" onclick={() => put([...frame].reverse())}>{t("osdEd.flipV", "上下反転")}</button>
      </div>
    </div>
    <div class="paper">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="grid"
        style:--w={graphic.width}
        style:--h={graphic.height}
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={() => (stroke = null)}
        oncontextmenu={(e) => e.preventDefault()}
        data-tip={t("osdEd.gridTip", "右ボタンで消す。Alt を押しながらで色を拾う")}
      >
        <canvas use:paint={{ rows: draft, palette: colors }}></canvas>
      </div>
    </div>
    <div class="frames">
      {#each graphic.frames as f, i}
        <button class="frame" class:on={index === i} aria-pressed={index === i} onclick={() => (at = i)}>
          <canvas use:paint={{ rows: i === index ? draft : f, palette: colors }}></canvas>
          <span>{i}</span>
        </button>
      {/each}
      <button class="small" onclick={addFrame} data-tip={t("osdEd.addFrame.title", "今のコマを写して次に足す")}>{t("osdEd.addFrame", "コマを追加")}</button>
      <div class="line">
        <button class="small" disabled={index === 0} onclick={() => moveFrame(-1)} aria-label={t("osdEd.frameBack", "コマを前へ")} data-tip={t("osdEd.frameBack", "コマを前へ")}><Icon name="chevron_left" /></button>
        <button class="small" disabled={index >= graphic.frames.length - 1} onclick={() => moveFrame(1)} aria-label={t("osdEd.frameForward", "コマを後ろへ")} data-tip={t("osdEd.frameForward", "コマを後ろへ")}><Icon name="chevron_right" /></button>
        <button class="small" onclick={removeFrame}>{t("osdEd.removeFrame", "削除")}</button>
      </div>
    </div>
  </div>
</section>

<style>
  .dots {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }
  .bar,
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .bar {
    padding: 6px 10px;
  }
  .bar label {
    color: var(--muted);
  }
  .bar input[type="number"] {
    width: 56px;
  }
  .grow {
    flex: 1;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 236px minmax(0, 1fr) 118px;
    gap: 12px;
    padding: 0 10px 10px;
  }
  .side,
  .frames {
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow-y: auto;
  }
  .tools {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
  }
  button.on {
    border-color: var(--accent);
    color: var(--accent);
  }
  .small {
    padding: 2px 7px;
  }
  .palette {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
  }
  .swatch {
    width: 26px;
    height: 26px;
    padding: 0;
    background: var(--c);
  }
  .swatch.on {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  input[type="color"] {
    width: 34px;
    height: 24px;
    padding: 0;
    border: 1px solid #3a3e4a;
    background: none;
  }
  .paper {
    container-type: size;
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: 0;
  }
  .grid {
    position: relative;
    aspect-ratio: var(--w) / var(--h);
    width: min(100cqw, 100cqh * var(--w) / var(--h));
    /* 透明なところが分かる市松模様 (1 マス = 1 ドット) */
    background: repeating-conic-gradient(#3b3f4a 0% 25%, #30343d 0% 50%) 0 0 / calc(200% / var(--w)) calc(200% / var(--h));
    cursor: crosshair;
    touch-action: none;
  }
  .grid::after {
    content: "";
    position: absolute;
    inset: 0;
    pointer-events: none;
    background:
      linear-gradient(to right, #0006 1px, transparent 1px) 0 0 / calc(100% / var(--w)) 100%,
      linear-gradient(to bottom, #0006 1px, transparent 1px) 0 0 / 100% calc(100% / var(--h));
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    image-rendering: pixelated;
  }
  .frame {
    display: grid;
    grid-template-columns: 1fr 16px;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
    background: #3b3f4a;
  }
  .frame canvas {
    height: auto;
    max-height: 48px;
    object-fit: contain;
  }
</style>
