<script lang="ts">
  // Google Fonts の Material Icons (https://fonts.google.com/icons、Apache License 2.0)。
  // 24×24 の塗りつぶし版のパスを埋め込んでいる (外部フォント・通信なし)。
  const PATHS = {
    play_arrow: "M8 5v14l11-7z",
    pause: "M6 19h4V5H6v14zm8-14v14h4V5h-4z",
    stop: "M6 6h12v12H6z",
    fiber_manual_record: "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z",
    fast_forward: "M4 18l8.5-6L4 6v12zm9-12v12l8.5-6L13 6z",
    fast_rewind: "M11 18V6l-8.5 6 8.5 6zm.5-6l8.5 6V6l-8.5 6z",
    skip_previous: "M6 6h2v12H6zm3.5 6 8.5 6V6z",
    refresh:
      "M17.65 6.35A7.95 7.95 0 0 0 12 4a8 8 0 1 0 7.73 10h-2.08A6 6 0 1 1 12 6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z",
    chevron_left: "M15.41 7.41 14 6l-6 6 6 6 1.41-1.41L10.83 12z",
    chevron_right: "M10 6 8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z",
    expand_more: "M16.59 8.59 12 13.17 7.41 8.59 6 10l6 6 6-6z",
    more_horiz:
      "M6 10c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm12 0c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm-6 0c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2z",
    check: "M9 16.17 4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z",
  } as const;

  let { name, size = "1.25em" }: { name: keyof typeof PATHS; size?: string } = $props();
</script>

<svg
  class="mi"
  viewBox="0 0 24 24"
  width={size}
  height={size}
  fill="currentColor"
  aria-hidden="true"
  focusable="false"><path d={PATHS[name]} /></svg
>

<style>
  .mi {
    display: block;
    flex: none;
  }
  /* アイコンを含むボタン・ラベルは縦横とも中央に揃える */
  :global(button:has(> svg.mi)),
  :global(.caret:has(> svg.mi)),
  :global(.sub:has(> svg.mi)) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.35em;
    line-height: 1;
  }
</style>
