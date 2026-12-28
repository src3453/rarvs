<script lang="ts">
  // ボタンで出す OSD のページの操作 (編集画面を開かなくても使える)
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { t } from "#lib/i18n.svelte.ts";
  import type { OsdPage, OsdStatus } from "#lib/osd.ts";

  let { pages }: { pages: OsdPage[] } = $props();
  const manual = $derived(pages.filter((p) => p.enabled && p.when.manual));
  let shown = $state.raw<string[]>([]);
  onMount(() => {
    const timer = setInterval(async () => {
      if (!manual.length) return;
      try {
        shown = (await invoke<OsdStatus>("osd_status")).shown;
      } catch {}
    }, 200);
    return () => clearInterval(timer);
  });
</script>

{#if manual.length}
  <div class="cues" role="group" aria-label={t("osdEd.cues", "OSD のページを出す")}>
    {#each manual as p (p.id)}
      {@const on = shown.includes(p.id)}
      <button class:on aria-pressed={on} onclick={() => invoke("osd_cue", { page: p.id, show: !on })}>{p.name || p.id}</button>
    {/each}
  </div>
{/if}

<style>
  .cues {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 4px 10px;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }
  button {
    padding: 2px 10px;
  }
  .on {
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
  }
</style>
