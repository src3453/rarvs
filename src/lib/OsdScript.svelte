<script lang="ts">
  // OSD のページを切り替える Lua のスクリプト
  import { t } from "#lib/i18n.svelte.ts";
  import type { OsdStatus } from "#lib/osd.ts";

  let { script = $bindable(), ids, status }: { script: string; ids: string[]; status: OsdStatus } = $props();

  const EMPTY = `function update(s)
  if s.changed then print(s.transport) end
end
`;
  /** 入力が落ち着いてから反映する (書いている途中のエラーを出さない) */
  let draft = $state(script);
  let sent = script;
  $effect(() => {
    // 元に戻す・見本の差し替えなど、外から変わった
    if (script !== sent) draft = sent = script;
  });
  $effect(() => {
    const text = draft;
    if (text === sent) return;
    const timer = setTimeout(apply, 600);
    return () => clearTimeout(timer);
  });
  function apply() {
    if (draft === sent) return;
    script = sent = draft;
  }

  let area: HTMLTextAreaElement;
  function onKey(e: KeyboardEvent) {
    if (e.key !== "Tab" || e.shiftKey || e.isComposing) return;
    e.preventDefault();
    area.setRangeText("  ", area.selectionStart, area.selectionEnd, "end");
    draft = area.value;
  }

  const FUNCTIONS = [
    { code: "show(id) / hide(id)", key: "osdEd.lua.show", ja: "ページを出す / 消す" },
    { code: "auto(id)", key: "osdEd.lua.auto", ja: "ページを「出す時」の条件に任せる" },
    { code: "restart(id)", key: "osdEd.lua.restart", ja: "ページを初めから出し直す" },
    { code: "set(name, value)", key: "osdEd.lua.set", ja: "{var:name} で文字に差し込む値を決める" },
    { code: "print(...)", key: "osdEd.lua.print", ja: "上の記録に書き出す" },
  ];
  const VALUES = [
    { code: "transport", key: "osdEd.lua.transport", ja: "loading / play / cue / review / still / stop" },
    { code: "changed, since", key: "osdEd.lua.changed", ja: "動作が変わった直後か、変わってからの秒数" },
    { code: "recording, tracking", key: "osdEd.lua.recording", ja: "録画中か、自動トラッキング中か" },
    { code: "position, duration", key: "osdEd.lua.position", ja: "映像の中の位置と長さ (秒)" },
    { code: "time", key: "osdEd.lua.time", ja: "始めてからの秒数" },
    { code: "audio_left, audio_right", key: "osdEd.lua.audio", ja: "音の大きさ (0〜1)" },
    { code: "tape, battery", key: "osdEd.lua.tape", ja: "テープ (分) とバッテリー (%) の残り" },
    { code: "hour, min, sec", key: "osdEd.lua.clock", ja: "いまの時刻" },
  ];
</script>

<h3>{t("osdEd.script", "スクリプト (Lua)")}</h3>
<p class="note">{t("osdEd.script.note", "条件だけでは書けない切り替えに使う。update(s) が 1 フィールドごとに呼ばれる。")}</p>
<textarea rows="18" spellcheck="false" wrap="off" bind:this={area} bind:value={draft} onkeydown={onKey} onblur={apply} aria-label={t("osdEd.script", "スクリプト (Lua)")}></textarea>
{#if status.script_error}
  <p class="error" role="alert">{t("osdEd.script.stopped", "止まっている: {error}", { error: status.script_error })}</p>
{/if}
{#if !script.trim() && !draft.trim()}<button onclick={() => { draft = EMPTY; apply(); }}>{t("osdEd.script.start", "ひな形を入れる")}</button>{/if}
{#if status.log.length}
  <h3>{t("osdEd.script.log", "記録")}</h3>
  <pre>{status.log.slice(-12).join("\n")}</pre>
{/if}
<h3>{t("osdEd.script.pages", "ページの名前")}</h3>
<p class="note"><code>{ids.length ? ids.join(", ") : "—"}</code></p>
<h3>{t("osdEd.script.functions", "使える関数")}</h3>
<dl>{#each FUNCTIONS as f (f.code)}<dt><code>{f.code}</code></dt><dd>{t(f.key, f.ja)}</dd>{/each}</dl>
<h3>{t("osdEd.script.values", "s の中身")}</h3>
<dl>{#each VALUES as f (f.code)}<dt><code>{f.code}</code></dt><dd>{t(f.key, f.ja)}</dd>{/each}</dl>

<style>
  h3 {
    margin: 16px 0 6px;
    font-size: 13px;
  }
  h3:first-child {
    margin-top: 0;
  }
  textarea,
  pre {
    width: 100%;
    box-sizing: border-box;
    padding: 6px;
    background: #101115;
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    font: 12px/1.5 "Cascadia Mono", Consolas, "MS Gothic", monospace;
  }
  textarea {
    resize: vertical;
    tab-size: 2;
  }
  pre {
    margin: 0;
    overflow-x: auto;
  }
  .note,
  dd {
    margin: 6px 0;
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.5;
  }
  dl {
    margin: 0;
  }
  dd {
    margin: 0 0 6px;
  }
  code {
    font: 12px "Cascadia Mono", Consolas, monospace;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .error {
    margin: 6px 0;
    color: var(--danger);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
</style>
