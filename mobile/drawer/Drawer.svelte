<script lang="ts">
  import {
    groups, help, getPath, setPath, isActive, applyDiff, retarget, setTapeSpeed,
    type Control, type Params, type TapeSpeed,
  } from "../../src/lib/params.ts";
  import { tapePathCategories } from "../../src/lib/presets.ts";
  import { t, pLabel, pHelp, pOption, pGroupTitle, pGroupNote, pPreset, pPresetCategory, pUnit } from "../../src/lib/i18n.svelte.ts";

  /** Implemented by MainActivity. */
  type Bridge = { defaults(): string; load(): string; save(json: string): void };
  const bridge = (window as unknown as { Rarvs: Bridge }).Rarvs;

  // Paths that the desktop engine or GUI handles outside rarvs-ntsc's Pipeline,
  // so they would have no effect here. Fonts need a file picker.
  const unsupported = /^(muse|wvhs|dvd|ld|vcd|crt|image|source)\./;
  const shown = groups
    .map((g) => ({ ...g, controls: g.controls.filter((c) => !unsupported.test(c.path) && c.kind !== "font") }))
    .filter((g) => g.controls.length > 0);

  const defaults: Params = JSON.parse(bridge.defaults());
  function stored(): Params {
    try {
      const json = bridge.load();
      if (json) return applyDiff(defaults, JSON.parse(json));
    } catch {}
    return structuredClone(defaults);
  }

  let params = $state<Params>(stored());
  let open = $state<Record<string, boolean>>({});
  let helpPath = $state("");

  // TITLER edits the parameters on the native side.
  (window as unknown as { reload: () => void }).reload = () => (params = stored());

  function commit(next?: Params) {
    if (next) params = next;
    bridge.save(JSON.stringify($state.snapshot(params)));
  }

  function set(path: string, value: unknown) {
    const snap = $state.snapshot(params) as Params;
    setPath(snap, path, value);
    // The tape speed brings its bandwidths, noise and sound.
    if (path === "deck.tape_speed") return commit(setTapeSpeed(snap, value as TapeSpeed));
    // The standard and the tape format bring their own carriers and bandwidths.
    const retargets = path === "standard" || path === "tape.format";
    commit(retargets ? retarget(snap, snap.standard, snap.tape.format, path === "tape.format") : snap);
  }

  function applyPreset(select: HTMLSelectElement) {
    const [category, index] = select.value.split(":").map(Number);
    const preset = tapePathCategories[category]?.presets[index];
    select.value = "";
    if (!preset) return;
    const standard = preset.diff.standard ?? defaults.standard;
    const format = preset.diff.tape?.format ?? defaults.tape.format;
    const base = retarget(defaults, standard, format, preset.diff.tape?.format !== undefined);
    commit(applyDiff(base, preset.diff));
  }

  const value = (c: Control) => getPath(params, c.path);
</script>

<header>
  <select onchange={(e) => applyPreset(e.currentTarget)}>
    <option value="" selected disabled>{t("preset.placeholder", "プリセット…")}</option>
    {#each tapePathCategories as c, i}
      <optgroup label={pPresetCategory(c.name)}>
        {#each c.presets as p, j}<option value={`${i}:${j}`}>{pPreset(p.name)}</option>{/each}
      </optgroup>
    {/each}
  </select>
  <button onclick={() => commit(structuredClone(defaults))}>{t("preset.reset", "初期値")}</button>
</header>

{#each shown as g}
  <section>
    <button class="title" onclick={() => (open[g.title] = !open[g.title])}>
      {open[g.title] ? "▼" : "▶"} {pGroupTitle(g.title)}
    </button>
    {#if open[g.title]}
      {#if g.note}<p class="note">{pGroupNote(g.title, g.note)}</p>{/if}
      {#each g.controls as c (c.path)}
        <div class="row" class:inactive={!isActive(params, c.path)}>
          <button class="name" onclick={() => (helpPath = helpPath === c.path ? "" : c.path)}>{pLabel(c.path, c.label)}</button>
          {#if c.kind === "bool"}
            <input type="checkbox" checked={value(c)} onchange={(e) => set(c.path, e.currentTarget.checked)} />
          {:else if c.kind === "select"}
            <select value={value(c)} onchange={(e) => set(c.path, e.currentTarget.value)}>
              {#each c.options as o}<option value={o.value}>{pOption(c.path, o.value, o.label)}</option>{/each}
            </select>
          {:else if c.kind === "range"}
            <span class="number">{Number(value(c).toFixed(4))} {c.unit ? pUnit(c.unit) : ""}</span>
            <input type="range" min={c.min} max={c.max} step={c.step} value={value(c)}
              oninput={(e) => set(c.path, Number(e.currentTarget.value))} />
          {:else if c.kind === "text"}
            <input type="text" value={value(c)} placeholder={c.placeholder} onchange={(e) => set(c.path, e.currentTarget.value)} />
          {:else if c.kind === "markup"}
            <textarea rows="4" value={value(c)} onchange={(e) => set(c.path, e.currentTarget.value)}></textarea>
          {/if}
          {#if helpPath === c.path && help[c.path]}<p class="note">{pHelp(c.path, help[c.path])}</p>{/if}
        </div>
      {/each}
    {/if}
  </section>
{/each}

<style>
  :global(body) { margin: 0; padding: 8px 10px 40px; background: #14161a; color: #e6e6e6; font: 14px sans-serif; }
  :global(input), :global(select), :global(textarea), :global(button) { font: inherit; color: inherit; }
  header { display: flex; gap: 8px; margin-bottom: 8px; }
  header select { flex: 1; min-width: 0; }
  select, input[type="text"], textarea, header button { background: #23272e; border: 1px solid #3a3f48; border-radius: 6px; padding: 6px; }
  button.title, button.name { background: none; border: 0; padding: 0; text-align: left; }
  button.title { width: 100%; padding: 10px 0; font-weight: bold; border-top: 1px solid #2c3037; }
  .row { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 4px 8px; padding: 6px 0; }
  .row.inactive { opacity: 0.4; }
  .name { flex: 1; min-width: 40%; }
  .number { color: #9cf; font-variant-numeric: tabular-nums; }
  input[type="range"], textarea { width: 100%; }
  input[type="checkbox"] { width: 22px; height: 22px; }
  .note { width: 100%; margin: 4px 0; color: #9aa0a8; font-size: 12px; }
</style>
