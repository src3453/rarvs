<script lang="ts">
  // デバッグコンソール。ffmpeg の標準エラーなど、バックエンドが記録したログを流す。
  // タブを開く前の分もバックエンドが溜めているので、マウント時に取り込む。
  import { onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { t } from "#lib/i18n.svelte.ts";

  type LogLine = { id: number; t: number; source: string; text: string };

  let { open = false }: { open?: boolean } = $props();

  const MAX = 2000;
  let lines = $state.raw<LogLine[]>([]);
  let follow = $state(true);
  let filter = $state("");
  let box: HTMLDivElement | undefined = $state();

  function add(batch: LogLine[]) {
    if (!batch.length) return;
    const last = lines.length ? lines[lines.length - 1].id : 0;
    const fresh = batch.filter((l) => l.id > last);
    if (!fresh.length) return;
    const next = lines.concat(fresh);
    lines = next.length > MAX ? next.slice(next.length - MAX) : next;
  }

  onMount(() => {
    let unlisten: (() => void) | undefined;
    let dead = false;
    // 先にイベントを受け始め、そのあとスナップショットを取り込む (id で重複を除く)
    listen<LogLine>("debug-log", (e) => add([e.payload])).then((u) => {
      if (dead) u();
      else unlisten = u;
    });
    invoke<LogLine[]>("debug_log_snapshot")
      .then((snap) => {
        const ids = new Set(snap.map((s) => s.id));
        const merged = [...snap, ...lines.filter((l) => !ids.has(l.id))];
        merged.sort((a, b) => a.id - b.id);
        lines = merged.slice(-MAX);
      })
      .catch(() => {});
    return () => {
      dead = true;
      unlisten?.();
    };
  });

  const shown = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    return q ? lines.filter((l) => l.text.toLowerCase().includes(q) || l.source.toLowerCase().includes(q)) : lines;
  });

  $effect(() => {
    void shown;
    if (open && follow) tick().then(() => box && (box.scrollTop = box.scrollHeight));
  });

  function onScroll() {
    if (!box) return;
    follow = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
  }

  function stamp(ms: number) {
    const d = new Date(ms);
    const p = (n: number, w = 2) => String(n).padStart(w, "0");
    return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`;
  }

  async function clear() {
    await invoke("debug_log_clear").catch(() => {});
    lines = [];
  }

  async function copy() {
    const text = shown.map((l) => `${stamp(l.t)} [${l.source}] ${l.text}`).join("\n");
    try {
      await navigator.clipboard.writeText(text);
    } catch {}
  }
</script>

<section class="debug" hidden={!open}>
  {#if open}
    <header>
      <strong>{t("debug.title", "デバッグコンソール")}</strong>
      <span class="count">{t("debug.count", "{n} 行", { n: shown.length })}</span>
      <input
        type="search"
        bind:value={filter}
        placeholder={t("debug.filter", "絞り込み")}
        aria-label={t("debug.filter", "絞り込み")}
      />
      <label class="follow"><input type="checkbox" bind:checked={follow} />{t("debug.follow", "末尾に追従")}</label>
      <button class="small" onclick={copy}>{t("debug.copy", "コピー")}</button>
      <button class="small" onclick={clear}>{t("debug.clear", "クリア")}</button>
    </header>
    <div class="log" bind:this={box} onscroll={onScroll}>
      {#each shown as l (l.id)}
        <div class="row">
          <span class="ts">{stamp(l.t)}</span>
          <span class="src">{l.source}</span>
          <span class="txt">{l.text}</span>
        </div>
      {:else}
        <div class="empty">{t("debug.empty", "ログはまだありません")}</div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .debug {
    border-top: 1px solid var(--line);
    background: #0c0d10;
    padding: 6px 8px 8px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--muted);
    font-size: 11.5px;
    padding-bottom: 6px;
  }
  header strong {
    color: var(--text);
    font-size: 12px;
  }
  .count {
    font-variant-numeric: tabular-nums;
  }
  header input[type="search"] {
    margin-left: auto;
    width: 160px;
  }
  .follow {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .log {
    height: 200px;
    overflow: auto;
    background: #000;
    border: 1px solid var(--line);
    border-radius: 3px;
    padding: 4px 6px;
    font: 11.5px/1.45 Consolas, "Cascadia Mono", monospace;
    user-select: text;
  }
  .row {
    display: flex;
    gap: 8px;
    white-space: pre-wrap;
    word-break: break-all;
  }
  .ts {
    color: rgba(255, 255, 255, 0.4);
    flex: none;
  }
  .src {
    color: #7fb0ff;
    flex: none;
  }
  .txt {
    color: var(--text);
  }
  .empty {
    color: var(--muted);
  }
</style>
