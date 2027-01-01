<script lang="ts">
  // Web 版のヘルプ。起動時に出し、ツールバーの「ヘルプ」からも開ける
  import { t } from "#lib/i18n.svelte.ts";

  let { skip = $bindable(), onclose }: { skip: boolean; onclose: () => void } = $props();

  const DOWNLOAD = "https://github.com/src3453/rarvs/releases/tag/nightly";

  let dialog: HTMLDialogElement;
  $effect(() => dialog.showModal());

  const STEPS = [
    { key: "web.help.input", ja: "入力を選ぶ", textKey: "web.help.input.text", textJa: "上の「テストパターン」「カメラ」「ファイルを開く…」から選びます。動画はこの画面へのドロップでも開けます。カメラの映像と動画はこのブラウザの中だけで処理し、外へは送りません。" },
    { key: "web.help.adjust", ja: "劣化を変える", textKey: "web.help.adjust.text", textJa: "「かんたん」では、機器をつないでつまみを回します。「詳細」では、すべての値を 1 つずつ変えられます。プリセットはどちらでも選べます。" },
    { key: "web.help.look", ja: "信号を見る", textKey: "web.help.look.text", textJa: "映像の下のタブで、映像波形・ベクトルスコープ・オシロスコープ・生信号を開きます。" },
    { key: "web.help.export", ja: "動画に書き出す", textKey: "web.help.export.text", textJa: "「動画を書き出し…」で、開いている動画の全体に劣化を掛けて MP4 に保存します。音声も処理します。終わるまでこのページを開いておいてください。" },
    { key: "web.help.osd", ja: "文字を重ねる", textKey: "web.help.osd.text", textJa: "「OSD を編集…」で、日付やカウンタなどの画面表示を作ります。" },
  ];
  const KEYS = [
    { keys: "Space", key: "web.help.key.play", ja: "動画を再生する・一時停止する" },
    { keys: "F11", key: "web.help.key.immersive", ja: "イマーシブ (全画面) に入る・出る" },
    { keys: "Enter / ↑ ↓ ← →", key: "web.help.key.menu", ja: "イマーシブ中にメニューを開く・選ぶ・変える" },
    { keys: "Ctrl + F", key: "web.help.key.search", ja: "「詳細」の項目を検索する" },
    { keys: "Shift + ← →", key: "web.help.key.fine", ja: "選んだつまみを細かく動かす" },
  ];
</script>

<dialog bind:this={dialog} {onclose} aria-labelledby="web-help-title">
  <h2 id="web-help-title">{t("web.help.title", "RARVS Web 版")}</h2>
  <p>{t("web.help.about", "VHS などの古い映像機器の画を、信号の段階から再現するシミュレーターです。この Web 版はブラウザの中だけで動きます。")}</p>
  <div class="speed">
    <p>
      <strong>{t("web.help.slow", "Web 版の動作は遅く、映像がなめらかに動かないことがあります。")}</strong>
      {t("web.help.standalone", "パフォーマンスを求めるなら、スタンドアロン版 (Windows・Linux・macOS) をダウンロードしてください。")}
    </p>
    <a href={DOWNLOAD} target="_blank" rel="noopener">{t("web.help.download", "スタンドアロン版をダウンロード")}</a>
  </div>

  <h3>{t("web.help.usage", "使い方")}</h3>
  <dl>
    {#each STEPS as s (s.key)}
      <dt>{t(s.key, s.ja)}</dt>
      <dd>{t(s.textKey, s.textJa)}</dd>
    {/each}
  </dl>

  <h3>{t("web.help.keys", "キーとマウス")}</h3>
  <dl>
    {#each KEYS as k (k.key)}
      <dt><kbd>{k.keys}</kbd></dt>
      <dd>{t(k.key, k.ja)}</dd>
    {/each}
    <dt>{t("web.help.mouse.double", "ダブルクリック")}</dt>
    <dd>{t("web.help.mouse.double.text", "つまみを既定の値に戻す")}</dd>
    <dt>{t("web.help.mouse.right", "右クリック")}</dt>
    <dd>{t("web.help.mouse.right.text", "スライダーの値を数字で入れる")}</dd>
  </dl>

  <h3>{t("web.help.missing", "Web 版では使えないもの")}</h3>
  <p>{t("web.help.missing.text", "プレビューの音声 (書き出した動画には入ります)、画像と信号ファイルの読み込み、録画、早送りと巻き戻し、設定の保存と読込、ウィンドウの取り込み、NDI・Spout、CRT シェーダー、OSD のスクリプト。")}</p>

  <footer>
    <label><input type="checkbox" bind:checked={skip} /> {t("web.help.skip", "次回から表示しない")}</label>
    <!-- svelte-ignore a11y_autofocus -->
    <button autofocus onclick={() => dialog.close()}>{t("osdEd.close", "閉じる")}</button>
  </footer>
</dialog>

<style>
  dialog {
    box-sizing: border-box;
    width: min(620px, calc(100vw - 24px));
    max-height: calc(100dvh - 24px);
    padding: 20px 24px 0;
    overflow-y: auto;
    background: var(--panel);
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 8px;
    line-height: 1.7;
  }
  dialog::backdrop {
    background: #000a;
  }
  h2 {
    margin: 0 0 6px;
    font-size: 20px;
  }
  h3 {
    margin: 18px 0 6px;
    font-size: 14px;
  }
  p {
    margin: 0;
  }
  .speed {
    margin-top: 14px;
    padding: 12px 0;
    border-block: 1px solid var(--line);
  }
  .speed a {
    display: inline-block;
    margin-top: 10px;
    padding: 6px 14px;
    border-radius: 6px;
    background: var(--accent);
    color: #0b0d12;
    font-weight: 600;
    text-decoration: none;
  }
  .speed a:hover {
    filter: brightness(1.1);
  }
  a:focus-visible,
  button:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 16px;
    margin: 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  kbd {
    font: inherit;
  }
  footer {
    position: sticky;
    bottom: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 18px;
    padding: 12px 0;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }
  footer label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  button {
    padding: 5px 18px;
    border: 1px solid #3a3e4a;
    border-radius: 6px;
    background: #2a2d36;
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }
  button:hover {
    border-color: var(--accent);
  }
  @media (max-width: 520px) {
    dialog {
      padding-inline: 16px;
    }
    dl {
      grid-template-columns: minmax(0, 1fr);
      gap: 0;
    }
    dd {
      margin-bottom: 8px;
    }
  }
</style>
