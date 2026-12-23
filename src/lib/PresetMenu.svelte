<script lang="ts">
  import Menu from "#lib/Menu.svelte";
  import { pPreset, pPresetCategory, pPresetNote, t } from "#lib/i18n.svelte.ts";
  import type { Preset, PresetCategory } from "#lib/presets.ts";

  // 組み込みプリセットを、カテゴリの見出しと説明を付けた一覧から選ぶ
  let { categories, onapply }: { categories: PresetCategory[]; onapply: (preset: Preset) => void } = $props();
</script>

<div class="preset-menu">
  <Menu
    label={t("preset.placeholder", "プリセット…")}
    title={t("preset.title", "目的や映像フォーマットからプリセットを選ぶ。設定を初期値に戻してから適用する (CRT・OSD・入力の配置はそのまま)")}
  >
    {#snippet children(close)}
      <div class="presets">
        {#each categories as c (c.name)}
          <div role="group" aria-label={pPresetCategory(c.name)}>
            <div class="category">{pPresetCategory(c.name)}</div>
            {#each c.presets as p (p.name)}
              <button class="preset" role="menuitem" onclick={() => { close(); onapply(p); }}>
                {pPreset(p.name)}
                <span class="note">{pPresetNote(p.note)}</span>
              </button>
            {/each}
          </div>
        {/each}
      </div>
    {/snippet}
  </Menu>
</div>

<style>
  /* 一覧は、position: relative を付けた親の幅いっぱいに開く */
  .preset-menu {
    flex: 1;
    min-width: 0;
  }
  .preset-menu :global(.menu) {
    position: static;
    display: block;
  }
  .preset-menu :global(.pop) {
    right: 0;
    max-width: none;
  }
  .preset-menu :global(.trigger) {
    width: 100%;
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .presets {
    max-height: min(70vh, 640px);
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: #4a4e5a transparent;
  }
  .category {
    position: sticky;
    top: 0;
    padding: 6px 8px 4px;
    background: var(--panel);
    color: var(--accent);
    font-size: 11.5px;
    font-weight: 600;
  }
  .preset {
    display: block;
    width: 100%;
    padding: 5px 8px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    color: var(--text);
    font: inherit;
    line-height: 1.4;
    text-align: left;
  }
  .preset:hover,
  .preset:focus-visible {
    background: #2a2d36;
  }
  .note {
    display: block;
    color: var(--muted);
    font-size: 11.5px;
  }
</style>
