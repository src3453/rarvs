<script lang="ts">
  // 色と不透明度。値は #rrggbb / #rrggbbaa (空なら「なし」)。読むときは色名と #rgb も受け付ける
  import { t } from "#lib/i18n.svelte.ts";

  let {
    value = $bindable(),
    label,
    optional = false,
    fallback = "#000000",
  }: { value: string; label: string; optional?: boolean; fallback?: string } = $props();

  const NAMES: Record<string, string> = {
    white: "#ffffff", black: "#000000", red: "#ff0000", green: "#00ff00", blue: "#0000ff", yellow: "#ffff00",
    cyan: "#00ffff", magenta: "#ff00ff", gray: "#808080", orange: "#ff8000",
  };

  const parsed = $derived.by(() => {
    const v = NAMES[value.trim().toLowerCase()] ?? value.trim().toLowerCase();
    if (/^#[0-9a-f]{3}$/.test(v)) return { rgb: "#" + [...v.slice(1)].map((c) => c + c).join(""), alpha: 255 };
    if (/^#[0-9a-f]{6}$/.test(v)) return { rgb: v, alpha: 255 };
    if (/^#[0-9a-f]{8}$/.test(v)) return { rgb: v.slice(0, 7), alpha: parseInt(v.slice(7), 16) };
    return null;
  });

  /** 「なし」にする前の色 */
  let last = "";
  function toggle(on: boolean) {
    if (on) value = last || fallback;
    else {
      last = value;
      value = "";
    }
  }
  function set(rgb: string, alpha: number) {
    value = alpha >= 255 ? rgb : rgb + Math.round(alpha).toString(16).padStart(2, "0");
  }
</script>

<div class="color">
  {#if optional}
    <label class="name"><input type="checkbox" checked={!!parsed} onchange={(e) => toggle(e.currentTarget.checked)} />{label}</label>
  {:else}
    <span class="name">{label}</span>
  {/if}
  {#if parsed || !optional}
    {@const c = parsed ?? { rgb: fallback, alpha: 255 }}
    <input type="color" value={c.rgb} aria-label={label} oninput={(e) => set(e.currentTarget.value, c.alpha)} />
    <input
      type="range"
      min="0"
      max="255"
      value={c.alpha}
      aria-label={t("osdEd.alpha", "{name}の不透明度", { name: label })}
      data-tip={t("osdEd.alpha", "{name}の不透明度", { name: label })}
      oninput={(e) => set(c.rgb, Number(e.currentTarget.value))}
    />
    <span class="val">{Math.round((c.alpha / 255) * 100)} %</span>
  {/if}
</div>

<style>
  .color {
    display: grid;
    grid-template-columns: 104px 34px 1fr 46px;
    align-items: center;
    gap: 6px;
    min-height: 26px;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
  }
  input[type="color"] {
    width: 34px;
    height: 22px;
    padding: 0;
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    background: none;
  }
  input[type="range"] {
    width: 100%;
    min-width: 0;
  }
  .val {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
</style>
