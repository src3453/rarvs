<script lang="ts">
  // HTML のツールチップ。title 属性は macOS の WebView で出ないので、
  // 要素には data-tip を付け、ここで document 全体のイベントを受けて待ち時間なしで出す。
  // data-tip-plain を付けた要素は装飾しない。
  import { onMount, tick } from "svelte";
  import { annotate } from "./tooltip.ts";

  const ID = "app-tooltip";
  const GAP = 6;

  let text = $state("");
  let plain = $state(false);
  let box = $state<HTMLDivElement>();
  let pos = $state({ x: 0, y: 0 });
  let placed = $state(false);

  let target: Element | null = null;
  /** クリックした要素。ポインタが離れるまで出し直さない */
  let suppressed: Element | null = null;
  let tabbed = false;

  const lines = $derived(annotate(text, plain));

  const observer = new MutationObserver(() => {
    if (!target) return;
    if (!target.isConnected) hide();
    else if ((target.getAttribute("data-tip") ?? "") !== text) update();
  });

  function hide() {
    observer.disconnect();
    target?.removeAttribute("aria-describedby");
    target = null;
    text = "";
    placed = false;
  }

  function show(el: Element | null) {
    if (el === target) return;
    hide();
    if (!el) return;
    target = el;
    observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-tip"] });
    update();
  }

  async function update() {
    const el = target;
    if (!el) return;
    text = el.getAttribute("data-tip") ?? "";
    plain = el.hasAttribute("data-tip-plain");
    if (text) el.setAttribute("aria-describedby", ID);
    await tick();
    if (target === el && box) place(el, box);
  }

  const clamp = (v: number, size: number, limit: number) => Math.max(GAP, Math.min(v, limit - size - GAP));

  function place(el: Element, tip: HTMLElement) {
    const r = el.getBoundingClientRect();
    const w = tip.offsetWidth;
    const h = tip.offsetHeight;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    // 右のパネルの中は、操作する欄を隠さないようにパネルの左側へ出す
    const side = el.closest("aside")?.getBoundingClientRect();
    if (side && side.left >= w + GAP * 2) {
      pos = { x: side.left - w - GAP, y: clamp(r.top, h, vh) };
    } else {
      const below = r.bottom + GAP + h <= vh || r.top < h + GAP * 2;
      pos = { x: clamp(r.left, w, vw), y: clamp(below ? r.bottom + GAP : r.top - h - GAP, h, vh) };
    }
    placed = true;
  }

  const tipOf = (node: EventTarget | null) => (node instanceof Element ? node.closest("[data-tip]") : null);

  onMount(() => {
    const abort = new AbortController();
    const on = <K extends keyof DocumentEventMap>(type: K, fn: (e: DocumentEventMap[K]) => void) =>
      document.addEventListener(type, fn, { capture: true, signal: abort.signal });

    on("pointerover", (e) => {
      const el = tipOf(e.target);
      if (el && el === suppressed) return;
      suppressed = null;
      show(el);
    });
    on("pointerout", (e) => {
      if (!e.relatedTarget) hide();
    });
    on("pointerdown", (e) => {
      tabbed = false;
      suppressed = tipOf(e.target);
      hide();
    });
    on("keydown", (e) => {
      tabbed = e.key === "Tab";
      hide();
    });
    on("focusin", (e) => {
      if (tabbed) show(tipOf(e.target));
    });
    on("focusout", () => {
      if (tabbed) hide();
    });
    on("scroll", hide);
    window.addEventListener("blur", hide, { signal: abort.signal });
    window.addEventListener("resize", hide, { signal: abort.signal });

    return () => {
      abort.abort();
      hide();
    };
  });
</script>

{#if text}
  <div bind:this={box} id={ID} role="tooltip" class="tip" class:placed style:left="{pos.x}px" style:top="{pos.y}px">
    {#each lines as line}
      <p class:hint={line.hint}>
        {#each line.sentences as s}<span class:warn={s.warn}
            >{#each s.tokens as token}{#if token.kind === "text"}{token.text}{:else if token.kind === "strong"}<strong
                  >{token.text}</strong
                >{:else if token.kind === "key"}<kbd>{token.text}</kbd>{:else if token.kind === "code"}<code>{token.text}</code
                >{:else}<span class="value">{token.text}</span>{/if}{/each}</span
          >{/each}
      </p>
    {/each}
  </div>
{/if}

<style>
  /* 無効な欄は WebKit でイベントが来ないので、親の data-tip で受ける */
  :global([data-tip] :disabled) {
    pointer-events: none;
  }
  .tip {
    position: fixed;
    z-index: 10000;
    visibility: hidden;
    box-sizing: border-box;
    width: max-content;
    max-width: min(360px, calc(100vw - 12px));
    max-height: calc(100vh - 12px);
    overflow: hidden;
    padding: 7px 10px;
    border: 1px solid #454a57;
    border-radius: 6px;
    background: #262932;
    box-shadow: 0 6px 20px rgb(0 0 0 / 0.5);
    color: var(--text);
    font-size: 12px;
    line-height: 1.55;
    text-align: left;
    overflow-wrap: anywhere;
    pointer-events: none;
  }
  .tip.placed {
    visibility: visible;
  }
  p {
    margin: 0;
  }
  p + p {
    margin-top: 4px;
  }
  .hint {
    color: var(--muted);
    font-size: 11px;
  }
  strong {
    color: #fff;
    font-weight: 700;
  }
  .value {
    color: var(--accent);
    font-weight: 600;
  }
  .warn,
  .warn strong {
    color: #ffc861;
  }
  kbd,
  code {
    font-family: ui-monospace, Consolas, monospace;
    font-size: 0.95em;
  }
  kbd {
    padding: 0 4px;
    border: 1px solid #5a606e;
    border-radius: 4px;
    background: #1d1f25;
    color: var(--text);
  }
  code {
    color: #9fe0b0;
  }
</style>
