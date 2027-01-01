<script lang="ts">
  import { numeric } from "#lib/numeric.ts";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { onMount, untrack } from "svelte";
  import { parseQuery, search, segments, type SearchResult } from "#lib/search.ts";
  import { groups as allGroups, help, getPath, setPath, isActive, isBetacamFormat, isDigitalFormat, applyDiff, retarget, setDvdCodec, setTapeSpeed, pathSwitches as allPathSwitches, type Params, type Standard, type TapeFormat, type TapeSpeed } from "#lib/params.ts";
  import { engineMessage, i18n, pGroupNote, pGroupTitle, pHelp, pLabel, pOption, pUnit, sourceName, t } from "#lib/i18n.svelte.ts";
  import Scopes from "#lib/Scopes.svelte";
  import Icon from "#lib/Icon.svelte";
  import Oscilloscope from "#lib/Oscilloscope.svelte";
  import SyncView from "#lib/SyncView.svelte";
  import PerformanceHistory from "#lib/PerformanceHistory.svelte";
  import DebugConsole from "#lib/DebugConsole.svelte";
  import { PERF_COLORS, PERF_INTERVALS, PERF_WINDOW_MS, perfMs, type PerfKey, type PerfSample } from "#lib/perf.ts";
  import AudioScope from "#lib/AudioScope.svelte";
  import ScopeOverlay from "#lib/ScopeOverlay.svelte";
  import LumaEq from "#lib/LumaEq.svelte";
  import Immersive from "#lib/Immersive.svelte";
  import OsdCues from "#lib/OsdCues.svelte";
  import OsdEditor from "#lib/OsdEditor.svelte";
  import SignalWizard from "#lib/SignalWizard.svelte";
  import { isSignalPath, SIGNAL_EXTS, type Quality } from "#lib/signal.ts";
  import Menu from "#lib/Menu.svelte";
  import Tooltip from "#lib/Tooltip.svelte";
  import PresetMenu from "#lib/PresetMenu.svelte";
  import { presetCategories, type Preset } from "#lib/presets.ts";
  import Simple from "#lib/Simple.svelte";
  import type { PlaybackInfo, TapeMode } from "#lib/playback.ts";
  import { macroBase, macroValues, setSpeed, setStandard, setTapeFormat } from "#lib/simple.ts";
  import { BUILTIN_FONTS, isFontFile, isKanjiRom } from "#lib/osd.ts";
  import HelpCard from "#lib/HelpCard.svelte";
  import { WEB } from "#lib/web.ts";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { getCurrentWindow } from "@tauri-apps/api/window";

  type Stats = {
    source: string;
    video_path?: string | null;
    /** 取り込んだ信号の復号の状態 */
    signal?: Quality | null;
    fields_per_sec: number;
    camera_ms: number;
    encode_ms: number;
    tape_ms: number;
    rf_ms: number;
    decode_ms: number;
    capture_ms: number;
    crt_ms: number;
    crt_version: number;
    /** MUSE の経路を通している (encode_ms / decode_ms は MUSE の 1 フレームぶん) */
    muse: boolean;
    /** MUSE の復号フレーム数 [フレーム/s] */
    muse_fps: number;
    /** MUSE を GPU で処理している */
    muse_gpu: boolean;
    /** DVD-Video の経路を通している */
    dvd: boolean;
    /** DVD-Video の画素処理を GPU で行っている */
    dvd_gpu: boolean;
    /** Video CD (MPEG-1) の経路を通している */
    vcd: boolean;
    /** LaserDisc の経路を通している */
    ld: boolean;
    /** LaserDisc のアドレス表示 (CAV #123 / CLV 0:01:02) */
    ld_label: string;
    /** 直前に再生したフィールドのドロップアウト数 */
    ld_dropouts: number;
    /** CED の経路を通している */
    ced: boolean;
    /** CED の再生時間 [分] */
    ced_label: string;
    /** 1 ライン前の信号に置き換えた割合 [%] */
    ced_substituted: number;
    /** 溝飛びの回数と、DAXI による補正の回数 */
    ced_skips: number;
    ced_kicks: number;
    codec_q: number | null;
    codec_kbit: number | null;
    recording: string | null;
    error: string | null;
  };
  type ShaderParam = { id: string; description: string; initial: number; min: number; max: number; step: number };
  type CrtInfo = { preset: string; loading: boolean; error: string | null; gpu: string | null; params: ShaderParam[] };
  type ExportProgress = { done: number; total: number | null; finished: boolean; error: string | null };
  type PerformanceSegment = { key: PerfKey; label: string; ms: number };
  type SpoutSender = { name: string; width: number; height: number };
  type OutputKind = "ndi" | "spout";
  type OutputInfo = { kind: OutputKind; name: string };
  type WindowInfo = { title: string; hwnd: number; width: number; height: number };

  // Web 版にない機能 (静止画の読み込み・GPU・CRT シェーダー) の設定は出さない
  const groups = WEB
    ? allGroups
        .filter((g) => !g.controls[0].path.startsWith("image."))
        .map((g) => ({ ...g, controls: g.controls.filter((c) => !c.path.endsWith(".gpu")) }))
    : allGroups;
  const pathSwitches = WEB ? allPathSwitches.filter((c) => c.path !== "crt.enabled") : allPathSwitches;

  // ---- Web 版のヘルプ ----
  const HELP_KEY = "vhs-web-help";
  let helpSkip = $state<boolean>(
    (() => {
      try {
        return localStorage.getItem(HELP_KEY) === "0";
      } catch {
        return false;
      }
    })(),
  );
  let helpOpen = $state(WEB && untrack(() => !helpSkip));
  function closeHelp() {
    helpOpen = false;
    try {
      localStorage.setItem(HELP_KEY, helpSkip ? "0" : "1");
    } catch {}
  }

  let params = $state<Params | null>(null);
  let defaults = $state.raw<Params | null>(null);
  let stats = $state<Stats | null>(null);
  /** 動画ファイルの再生位置 (ファイルを開いていないときは null) */
  let playback = $state<PlaybackInfo | null>(null);
  /** シークバーをつまんでいるあいだの位置 (秒)。離したら null に戻す */
  let seekPos = $state<number | null>(null);
  /** モニター (スピーカー) の音量 (0..1)。録音・書き出しの音声には掛からない */
  const VOLUME_KEY = "vhs-monitor-volume";
  function loadMonitorVolume(): number {
    try {
      const s = localStorage.getItem(VOLUME_KEY);
      if (s != null) {
        const v = Number(s);
        if (Number.isFinite(v)) return Math.min(1, Math.max(0, v));
      }
    } catch {}
    return 1;
  }
  let monitorVolume = $state(loadMonitorVolume());
  $effect(() => {
    const v = monitorVolume;
    invoke("set_monitor_volume", { volume: v });
    try {
      localStorage.setItem(VOLUME_KEY, String(v));
    } catch {}
  });
  /** デッキの動作音。プリセットには入れない */
  const DECK_SOUND_KEY = "vhs-deck-sound";
  type DeckSound = { enabled: boolean; volume: number; dull: boolean; cutoff: number; wait: boolean; record: boolean; export_insert: boolean };
  function loadDeckSound(): DeckSound {
    try {
      const s = JSON.parse(localStorage.getItem(DECK_SOUND_KEY) ?? "null");
      const v = Number(s?.volume);
      if (s && Number.isFinite(v))
        return {
          enabled: s.enabled === true,
          volume: Math.min(1, Math.max(0, v)),
          dull: s.dull === true,
          cutoff: Math.min(8000, Math.max(200, Number(s.cutoff) || 800)),
          wait: s.wait !== false,
          record: s.record === true,
          export_insert: s.export_insert === true,
        };
    } catch {}
    return { enabled: true, volume: 0.5, dull: false, cutoff: 800, wait: true, record: false, export_insert: false };
  }
  let deckSound = $state(loadDeckSound());
  $effect(() => {
    const settings = $state.snapshot(deckSound);
    const { dull, cutoff, ...rest } = settings;
    invoke("set_deck_sound", { settings: { ...rest, low_pass: dull ? cutoff : 0 } });
    try {
      localStorage.setItem(DECK_SOUND_KEY, JSON.stringify(settings));
    } catch {}
  });
  let cameras = $state<string[]>([]);
  let camera = $state("");
  let cameraScaling = $state("area");
  let windowTitle = $state("");
  let windowHwnd = $state<number | null>(null);
  // ウィンドウの音声の取り込みは macOS では未対応
  const IS_MAC = navigator.userAgent.includes("Macintosh");
  let windowAudio = $state(true);
  let windowMonitor = $state(true);
  let windows = $state<WindowInfo[]>([]);
  let windowsLoading = $state(false);
  /** false ならウィンドウ全体をキャプチャする */
  let windowCrop = $state(false);
  let windowCropX = $state(0);
  let windowCropY = $state(0);
  let windowCropWidth = $state(1280);
  let windowCropHeight = $state(720);
  let windowScaling = $state("area");
  // ---- NDI / Spout ----
  let ndiSources = $state<string[]>([]);
  /** NDI を使えない理由 (ランタイムがないなど) */
  let ndiError = $state<string | null>(null);
  /** null なら Spout のない OS */
  let spoutSenders = $state<SpoutSender[] | null>(null);
  let feedsLoading = $state(false);
  let feedScaling = $state("area");
  let ndiAudio = $state(true);
  let ndiMonitor = $state(true);
  let outputs = $state<OutputInfo[]>([]);
  const OUTPUT_KEY = "vhs-output";
  let outputPrefs = $state<{ name: string; square: boolean }>(
    (() => {
      const d = { name: "RARVS", square: true };
      try {
        return { ...d, ...JSON.parse(localStorage.getItem(OUTPUT_KEY) ?? "{}") };
      } catch {
        return d;
      }
    })(),
  );
  $effect(() => {
    const s = JSON.stringify(outputPrefs);
    try {
      localStorage.setItem(OUTPUT_KEY, s);
    } catch {}
  });
  const PATTERNS = [
    { kind: "pattern", key: "pattern.diagnostic", ja: "診断パターン" },
    { kind: "smpte", key: "pattern.smpte", ja: "SMPTE カラーバー" },
    { kind: "ebu", key: "pattern.ebu", ja: "EBU カラーバー" },
  ];
  const SCALINGS = [
    { value: "nearest", label: "Nearest" },
    { value: "bilinear", label: "Bilinear" },
    { value: "bicubic", label: "Bicubic" },
    { value: "area", label: "Area" },
    { value: "lanczos", label: "Lanczos" },
  ];
  let message = $state("");
  let exporting = $state<ExportProgress | null>(null);
  let canvas: HTMLCanvasElement;
  /** プレビューの表示の縦横比 (MUSE のフレーム 1122×1032 は 16:9、それ以外は 4:3) */
  let screenAspect = $state("4 / 3");
  /** オシロスコープのオーバーレイが重ねる先 (マウント後に入る) */
  let canvasEl = $state<HTMLCanvasElement>();
  let scopes: Scopes | undefined = $state();
  // 画面の下のパネル (タブで 1 つだけ開く。開いているタブを押すと閉じる)
  type PanelTab = "scopes" | "osc" | "audio" | "sync" | "perf" | "debug";
  const ALL_PANEL_TABS = [
    { id: "scopes", label: "panels.scopes", ja: "スコープ", title: "panels.scopes.title", titleJa: "映像波形とベクトルスコープ" },
    { id: "osc", label: "panels.osc", ja: "オシロスコープ", title: "panels.osc.title", titleJa: "コンポジット・Y・C・Pb・Pr をライン番号で選んで波形で見る" },
    { id: "audio", label: "panels.audio", ja: "音声オシロ", title: "panels.audio.title", titleJa: "処理した音声を波形で見る" },
    { id: "sync", label: "panels.sync", ja: "生信号", title: "panels.sync.title", titleJa: "コンポジット信号をデコードせずに白黒の画像で見る (帰線区間・同期も含めて全部。垂直同期で揃える)" },
    { id: "perf", label: "panels.perf", ja: "パフォーマンス", title: "panels.perf.title", titleJa: "各処理の処理時間の推移 (直近 60 秒)" },
    { id: "debug", label: "panels.debug", ja: "デバッグ", title: "panels.debug.title", titleJa: "ffmpeg の出力など、バックエンドのログ" },
  ] as const;
  // 再生中の音声とバックエンドのログは Web 版にない
  const PANEL_TABS = WEB ? ALL_PANEL_TABS.filter((tab) => tab.id !== "audio" && tab.id !== "debug") : ALL_PANEL_TABS;
  const PANEL_KEY = "vhs-panel-tab";
  let panelTab = $state<PanelTab | null>(
    (() => {
      try {
        const v = localStorage.getItem(PANEL_KEY);
        return PANEL_TABS.some((t) => t.id === v) ? (v as PanelTab) : null;
      } catch {
        return null;
      }
    })(),
  );
  $effect(() => {
    try {
      if (panelTab) localStorage.setItem(PANEL_KEY, panelTab);
      else localStorage.removeItem(PANEL_KEY);
    } catch {}
  });
  let crtInfo = $state<CrtInfo | null>(null);
  let crtVersion = -1;
  let crtFilter = $state("");

  // 表示モード (かんたん接続 / 詳細)。params は 1 つの共有オブジェクトで、
  // 切り替えでは中身を変更しない (最後に選んだモードだけを localStorage に残す)
  const SIMPLE_KEY = "vhs-simple-mode";
  let simpleMode = $state<boolean>(
    (() => {
      try {
        return localStorage.getItem(SIMPLE_KEY) !== "0";
      } catch {
        return true;
      }
    })(),
  );
  $effect(() => {
    try {
      localStorage.setItem(SIMPLE_KEY, simpleMode ? "1" : "0");
    } catch {}
  });

  // ---- パラメータ検索 ----
  // 検索中は一致したグループを自動で開き、一致しないグループは閉じる。
  // 検索をやめると、検索前に手で開閉していた状態に戻す。
  let paramQuery = $state("");
  let searchBox = $state<HTMLInputElement | null>(null);
  let tokens = $derived(parseQuery(paramQuery));
  let searching = $derived(tokens.length > 0);
  /** 検索していないときの開閉状態 (キー: "g0".., "paths", "crt", "crt-params") */
  let userOpen = $state<Record<string, boolean>>({ ...Object.fromEntries(groups.map((_, i) => [`g${i}`, i < 2])), paths: true });
  /** 検索中に手で開閉した分。検索語が変わったら捨てて自動の開閉に戻す */
  let searchOpen = $state<Record<string, boolean>>({});

  const optionLabels = (c: (typeof groups)[number]["controls"][number]) =>
    c.kind === "select" ? c.options.map((o) => pOption(c.path, o.value, o.label)) : [];

  /** グループごとの一致 (path → 結果) */
  let groupHits = $derived.by(() =>
    groups.map((g) => {
      const hits = new Map<string, SearchResult>();
      if (!searching) return hits;
      for (const c of g.controls) {
        const r = search(tokens, {
          label: pLabel(c.path, c.label),
          keys: [pGroupTitle(g.title), c.path],
          text: [pHelp(c.path, help[c.path] ?? ""), ...optionLabels(c)],
        });
        if (r) hits.set(c.path, r);
      }
      return hits;
    }),
  );

  // CRT セクションの固定の行
  const crtTitle = () => t("crt.title", "ブラウン管 (CRT シェーダー)");
  const CRT_ROWS = [
    { key: "enabled", label: "crt.enable", ja: "シェーダーを掛ける", text: "retroarch slang slangp" },
    { key: "preset", label: "crt.preset", ja: "プリセット", text: "slangp crt-royale" },
    { key: "height", label: "crt.height", ja: "録画・書き出しの高さ", text: "解像度" },
  ];
  let crtHits = $derived.by(() => {
    const rows = new Map<string, SearchResult>();
    const ps = new Map<string, SearchResult>();
    if (WEB || !searching) return { rows, params: ps };
    for (const r of CRT_ROWS) {
      const h = search(tokens, { label: t(r.label, r.ja), keys: [crtTitle()], text: [r.text] });
      if (h) rows.set(r.key, h);
    }
    const shader = crtInfo && params && crtInfo.preset === params.crt.preset ? crtInfo.params : [];
    for (const p of shader) {
      if (p.min === p.max) continue;
      const h = search(tokens, { label: p.description, keys: [t("crt.params", "シェーダーパラメータ"), p.id] });
      if (h) ps.set(p.id, h);
    }
    return { rows, params: ps };
  });
  let matchCount = $derived(groupHits.reduce((n, h) => n + h.size, 0) + crtHits.rows.size + crtHits.params.size);

  function isOpen(key: string, auto: boolean) {
    return searching ? (searchOpen[key] ?? auto) : (userOpen[key] ?? false);
  }
  function onToggle(key: string, e: Event) {
    const o = (e.currentTarget as HTMLDetailsElement).open;
    if (searching) searchOpen[key] = o;
    else userOpen[key] = o;
  }
  function onSearchInput() {
    searchOpen = {};
  }
  function onSearchKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      if (paramQuery) {
        paramQuery = "";
        searchOpen = {};
      } else searchBox?.blur();
      e.preventDefault();
    } else if (e.key === "Enter") {
      // 最初に一致したコントロールへ移る
      e.preventDefault();
      const el = document.querySelector<HTMLElement>(
        ".panel .hit :is(input:not([type=search]), select, textarea, button)",
      );
      el?.scrollIntoView({ block: "center" });
      el?.focus();
    }
  }
  /** 検索中に表示するか (一致しないグループを手で開いたときは全部見せる) */
  function shown(hits: Map<string, unknown>, key: string) {
    return !searching || hits.size === 0 || hits.has(key);
  }

  // CRT を有効にしたら (プリセットの読込なども含め) セクションを開き、無効にしたら閉じる
  $effect(() => {
    const en = !!params?.crt.enabled;
    untrack(() => (userOpen.crt = en));
  });
  const CRT_HEIGHTS = [720, 960, 1080, 1440, 2160];
  const FIELD_RATES: Record<Params["standard"], number> = { ntsc: 60000 / 1001, pal: 50 };
  // MUSE は 30 フレーム/s のフレーム単位で処理する
  let fieldBudgetMs = $derived(stats?.muse ? 1000 / 30 : 1000 / FIELD_RATES[params?.standard ?? "ntsc"]);
  let perfSegments = $derived.by((): PerformanceSegment[] => {
    if (!stats) return [];
    const codec = params?.dvd.video === "mpeg1" ? "MPEG-1" : "MPEG-2";
    return [
      { key: "camera", label: t("perf.camera", "入力・カメラ"), ms: stats.camera_ms },
      { key: "encode", label: stats.ld ? t("perf.encode.ld", "LaserDisc (CAV/CLV)") : stats.ced ? t("perf.encode.ced", "CED (溝 → 針 → プレイヤー)") : stats.dvd ? t("perf.encode.dvd", "DVD ({codec} → 接続)", { codec }) : stats.vcd ? t("perf.encode.vcd", "Video CD (MPEG-1)") : t("perf.encode", "エンコード"), ms: stats.encode_ms },
      { key: "tape", label: t("perf.tape", "テープ"), ms: stats.tape_ms },
      { key: "rf", label: "RF", ms: stats.rf_ms },
      { key: "decode", label: t("perf.decode", "デコード"), ms: stats.decode_ms },
      { key: "capture", label: t("perf.capture", "キャプチャ"), ms: stats.capture_ms },
      { key: "crt", label: "CRT", ms: stats.crt_ms },
    ];
  });
  let performanceSegments = $derived(perfSegments.filter((segment) => Number.isFinite(segment.ms) && segment.ms > 0));
  let perfLabels = $derived(Object.fromEntries(perfSegments.map((segment) => [segment.key, segment.label])) as Record<PerfKey, string>);
  let performanceTotalMs = $derived(performanceSegments.reduce((sum, segment) => sum + segment.ms, 0));
  let performanceOverBudget = $derived(performanceTotalMs > fieldBudgetMs);

  // ---- パフォーマンスの時系列 (グラフメニュー) ----
  // 取得間隔はステータスバーと時系列で共通。localStorage に残す
  const PERF_INTERVAL_KEY = "vhs-perf-interval";
  let perfIntervalMs = $state<number>(
    (() => {
      try {
        const v = Number(localStorage.getItem(PERF_INTERVAL_KEY));
        if ((PERF_INTERVALS as readonly number[]).includes(v)) return v;
      } catch {}
      return 500;
    })(),
  );
  $effect(() => {
    try {
      localStorage.setItem(PERF_INTERVAL_KEY, String(perfIntervalMs));
    } catch {}
  });
  /** 直近 60 秒ぶんのサンプル (古いものは捨てる) */
  let perfHistory = $state.raw<PerfSample[]>([]);
  function samplePerformance(s: Stats) {
    const sample: PerfSample = { t: performance.now(), ms: perfMs(s) };
    const cutoff = sample.t - PERF_WINDOW_MS;
    const old = perfHistory;
    let first = 0;
    while (first < old.length && old[first].t < cutoff) first++;
    const next = old.slice(first);
    next.push(sample);
    perfHistory = next;
  }

  // ---- ffmpeg の場所 (設定メニュー) ----
  // 選んだパスは localStorage に残し、起動時にバックエンドへ渡す。空なら内蔵 → PATH の順で探す
  const FFMPEG_KEY = "vhs-ffmpeg-path";
  type FfmpegInfo = { active: string; custom: string | null; bundled: boolean; h264: boolean; av1: boolean };
  let ffmpegInfo = $state<FfmpegInfo | null>(null);
  async function applyFfmpeg(path: string | null) {
    try {
      if (path) localStorage.setItem(FFMPEG_KEY, path);
      else localStorage.removeItem(FFMPEG_KEY);
    } catch {}
    ffmpegInfo = await invoke<FfmpegInfo>("set_ffmpeg_path", { path });
  }
  async function refreshFfmpeg() {
    try {
      ffmpegInfo = await invoke<FfmpegInfo>("get_ffmpeg_info");
    } catch (e) {
      console.error(e);
    }
  }
  async function chooseFfmpeg() {
    const path = await open({
      multiple: false,
      title: t("settings.ffmpeg.dialog", "ffmpeg の実行ファイルを選ぶ"),
      filters: navigator.userAgent.includes("Windows") ? [{ name: "ffmpeg", extensions: ["exe"] }] : undefined,
    });
    if (typeof path === "string") await applyFfmpeg(path).catch((e) => console.error(e));
  }
  function resetFfmpeg() {
    applyFfmpeg(null).catch((e) => console.error(e));
  }
  const CODEC_KEY = "vhs-video-codec";
  let videoCodec = $state<"av1" | "h264">(
    (() => {
      try {
        if (localStorage.getItem(CODEC_KEY) === "h264") return "h264";
      } catch {}
      return "av1";
    })(),
  );
  function setVideoCodec(c: "av1" | "h264") {
    videoCodec = c;
    try {
      localStorage.setItem(CODEC_KEY, c);
    } catch {}
    invoke("set_video_codec", { codec: c }).catch((e) => console.error(e));
  }
  invoke("set_video_codec", { codec: untrack(() => videoCodec) }).catch((e) => console.error(e));
  {
    let saved: string | null = null;
    try {
      saved = localStorage.getItem(FFMPEG_KEY);
    } catch {}
    applyFfmpeg(saved).catch((e) => console.error(e));
  }

  const VIDEO_EXTS = ["mp4", "mkv", "mov", "avi", "webm", "m4v", "mpg", "ts"];
  const IMAGE_EXTS = ["png", "jpg", "jpeg", "bmp", "webp", "exr"];

  async function run(f: () => Promise<unknown>) {
    try {
      message = "";
      await f();
    } catch (e) {
      message = String(e);
    }
  }

  // パラメータが変わるたびにエンジンへ送る
  $effect(() => {
    if (!params) return;
    const snap = $state.snapshot(params);
    invoke("set_params", { params: snap });
  });

  async function refreshCameras() {
    cameras = await invoke<string[]>("list_cameras");
    if (!cameras.includes(camera)) {
      camera = cameras.find((c) => c.includes("OBS Virtual Camera")) ?? cameras[0] ?? "";
    }
  }

  function openCamera() {
    run(async () => {
      const opened = await invoke<string | null>("open_source", { req: { kind: "camera", device: camera, scaling: cameraScaling } });
      // ブラウザがカメラの名前を教えるのは、使用を許可した後
      if (WEB) {
        await refreshCameras();
        if (opened) camera = opened;
      }
    });
  }

  async function refreshWindows() {
    windowsLoading = true;
    try {
      windows = await invoke<WindowInfo[]>("list_windows");
    } catch (e) {
      message = String(e);
    } finally {
      windowsLoading = false;
    }
  }

  function openWindow(title = windowTitle, hwnd = windowHwnd) {
    if (!title) {
      message = t("error.windowRequired", "キャプチャするウィンドウを選んでください");
      return;
    }
    if (windowCrop && (windowCropX < 0 || windowCropY < 0 || windowCropWidth < 1 || windowCropHeight < 1)) {
      message = t("error.crop", "クロップ位置は 0 以上、幅と高さは 1 以上にしてください");
      return;
    }
    windowTitle = title;
    windowHwnd = hwnd;
    // 幅・高さ 0 はクロップなし (ウィンドウ全体)
    const crop = windowCrop
      ? { crop_x: windowCropX, crop_y: windowCropY, crop_width: windowCropWidth, crop_height: windowCropHeight }
      : { crop_x: 0, crop_y: 0, crop_width: 0, crop_height: 0 };
    run(() =>
      invoke("open_source", {
        req: {
          kind: "window",
          title,
          hwnd,
          capture_audio: windowAudio,
          monitor_audio: windowMonitor,
          ...crop,
          scaling: windowScaling,
        },
      }),
    );
  }

  async function refreshFeeds() {
    feedsLoading = true;
    // NDI は見つかるまで時間がかかるので、Spout を先に出す
    await Promise.all([
      invoke<SpoutSender[] | null>("list_spout_senders").then((s) => (spoutSenders = s), (e) => (message = String(e))),
      invoke<string[]>("list_ndi_sources").then(
        (s) => ([ndiSources, ndiError] = [s, null]),
        (e) => ([ndiSources, ndiError] = [[], String(e)]),
      ),
    ]);
    feedsLoading = false;
  }

  function openNdi(name: string) {
    run(() =>
      invoke("open_source", {
        req: { kind: "ndi", name, capture_audio: ndiAudio, monitor_audio: ndiMonitor, scaling: feedScaling },
      }),
    );
  }

  function openSpout(name: string) {
    run(() => invoke("open_source", { req: { kind: "spout", name, scaling: feedScaling } }));
  }

  async function refreshOutputs() {
    outputs = await invoke<OutputInfo[]>("list_outputs");
  }

  function toggleOutput(kind: OutputKind) {
    run(async () => {
      try {
        if (outputs.some((o) => o.kind === kind)) await invoke("stop_output", { kind });
        else await invoke("start_output", { kind, name: outputPrefs.name, square: outputPrefs.square });
      } finally {
        await refreshOutputs();
      }
    });
  }

  function openPattern(kind: string) {
    run(() => invoke("open_source", { req: { kind } }));
  }

  async function openFile() {
    const path = await open({
      filters: WEB ? [{ name: t("dialog.video", "動画"), extensions: VIDEO_EXTS }] : [
        { name: t("dialog.videoImage", "動画・画像"), extensions: [...VIDEO_EXTS, ...IMAGE_EXTS] },
        { name: t("dialog.signal", "取り込んだ信号"), extensions: SIGNAL_EXTS },
        { name: t("dialog.all", "すべて"), extensions: ["*"] },
      ],
    });
    if (typeof path === "string") openPath(path);
  }

  /** ウィザードで読み方を決めている信号のファイル */
  let signalPath = $state<string | null>(null);
  const signalTape = $derived.by(() => {
    const format = params?.tape.format;
    if (!format || isDigitalFormat(format) || isBetacamFormat(format)) return null;
    for (const c of groups.flatMap((g) => g.controls)) {
      const o = c.path === "tape.format" && c.kind === "select" && c.options.find((o) => o.value === format);
      if (o) return pOption(c.path, o.value, o.label);
    }
    return format;
  });
  async function openSignal() {
    const path = await open({
      filters: [
        { name: t("dialog.signal", "取り込んだ信号"), extensions: SIGNAL_EXTS },
        { name: t("dialog.all", "すべて"), extensions: ["*"] },
      ],
    });
    if (typeof path === "string") signalPath = path;
  }

  function openPath(path: string) {
    if (!WEB && isSignalPath(path)) {
      if (immersive) setImmersive(false);
      signalPath = path;
      return;
    }
    run(() => invoke("open_source", { req: { kind: "file", path } }));
  }

  /** ファイルをウィンドウの上にドラッグしている */
  let dropping = $state(false);

  // ---- 動画ファイルの再生操作 ----
  const fmtTime = (secs: number) => {
    const s = Math.max(0, Math.floor(secs));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const ss = String(s % 60).padStart(2, "0");
    return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
  };
  function togglePlayback() {
    if (playback?.duration == null) return;
    setTapeMode(playback.mode === "play" ? "still" : "play");
  }
  function setTapeMode(mode: TapeMode) {
    run(() => invoke("playback_mode", { mode }));
  }
  /** 早送り・巻き戻し。もう一度押すと再生に戻る */
  const toggleSearch = (mode: TapeMode) => setTapeMode(playback?.mode === mode ? "play" : mode);
  /** 早送り・巻き戻しが使えるか (VHS のアナログ記録の経路だけ。取り込んだ信号では使えない) */
  const canSearch = $derived(
    !WEB && !!params && !stats?.signal && isActive(params, "deck.search_speed") && !params.dvd.enabled && !params.ld.enabled && !params.ced.enabled && !params.vcd.enabled,
  );
  async function seekTo(seconds: number) {
    // エンジンがシークを終えるまでスライダーをつまんだ位置のままにする (位置の跳ね返りを防ぐ)
    seekPos = seconds;
    await run(() => invoke("playback_seek", { seconds }));
    seekPos = null;
  }

  async function toggleRecording() {
    if (stats?.recording) {
      run(() => invoke("stop_recording"));
      return;
    }
    const path = await save({ defaultPath: "vhs_capture.mp4", filters: [{ name: t("dialog.mp4", "MP4"), extensions: ["mp4"] }] });
    if (path) run(() => invoke("start_recording", { path }));
  }

  async function startExport() {
    // 手順 1/2: 変換元の動画 (既存ファイル) を選ぶ。出力ファイル名は次のダイアログで指定する
    // すでに動画を読み込んでいるなら、その動画をそのまま入力にする
    const loaded = stats?.video_path ?? null;
    const input = loaded ?? await open({
      title: t("dialog.export.input", "書き出し 1/2: 変換元の動画ファイルを選択 (出力先は次の画面で指定)"),
      filters: [{ name: t("dialog.video", "動画"), extensions: VIDEO_EXTS }],
    });
    if (typeof input !== "string") return;
    // 取り込んだ信号は、ほかの媒体の経路を通さない
    const signal = !!stats?.signal;
    const muse = !signal && !!params?.muse.enabled;
    const wvhs = !signal && !!params?.wvhs.enabled;
    const dvd = !signal && !!params?.dvd.enabled;
    const ld = !signal && !!params?.ld.enabled;
    const ced = !signal && !!params?.ced.enabled;
    const vcd = !signal && !!params?.vcd.enabled;
    const output = await save({
      title: t("dialog.export.output", "書き出し 2/2: 保存先のファイル名を指定"),
      defaultPath: input.replace(/\.[^.\\/]+$/, "") + (signal ? "_decoded.mp4" : muse ? "_muse.mp4" : wvhs ? "_wvhs.mp4" : ld ? "_ld.mp4" : ced ? "_ced.mp4" : dvd ? (params?.dvd.video === "mpeg1" ? "_dvd-mpeg1.mp4" : "_dvd.mp4") : vcd ? "_vcd.mp4" : "_vhs.mp4"),
      filters: WEB || (wvhs && !muse)
        ? [{ name: t("dialog.mp4", "MP4"), extensions: ["mp4"] }]
        : muse
        ? [
            { name: t("dialog.mp4", "MP4"), extensions: ["mp4"] },
            // MUSE 信号 (museld の muse-16 形式: u16 LE、1 フレーム 1125 ライン × 480 サンプル)
            { name: t("dialog.museSignal", "MUSE 信号 (museld muse-16)"), extensions: ["u16"] },
          ]
        : ld || ced
        ? [{ name: t("dialog.mp4", "MP4"), extensions: ["mp4"] }]
        : [
            { name: t("dialog.mp4", "MP4"), extensions: ["mp4"] },
            // コンポジット信号の raw サンプル列 (FL2000 + osmo-fl2k などで実機のテレビへ)
            { name: t("dialog.rawS8", "コンポジット raw (fl2k_file 用 符号付き 8 bit)"), extensions: ["s8"] },
            { name: t("dialog.rawU8", "コンポジット raw (符号なし 8 bit)"), extensions: ["u8"] },
            { name: t("dialog.rawS16", "コンポジット raw (16 bit, 4fsc)"), extensions: ["s16"] },
          ],
    });
    if (!output) return;
    exporting = { done: 0, total: null, finished: false, error: null };
    run(() => invoke("start_export", { input, output }));
  }

  async function savePreset() {
    const path = await save({ defaultPath: "preset.json", filters: [{ name: t("dialog.json", "JSON"), extensions: ["json"] }] });
    if (path && params) run(() => invoke("save_preset", { path, params: $state.snapshot(params) }));
  }

  async function loadPreset() {
    const path = await open({ filters: [{ name: t("dialog.json", "JSON"), extensions: ["json"] }] });
    if (typeof path === "string") {
      run(async () => {
        params = await invoke<Params>("load_preset", { path });
      });
    }
  }

  async function pickCrtPreset() {
    if (!params) return;
    const cur = params.crt.preset;
    const file = await open({
      defaultPath: cur ? cur.replace(/[\\/][^\\/]*$/, "") : undefined,
      filters: [
        { name: t("dialog.slang", "slang プリセット"), extensions: ["slangp"] },
        { name: t("dialog.all", "すべて"), extensions: ["*"] },
      ],
    });
    if (typeof file === "string") {
      // 別のプリセットにはパラメータの上書きを持ち越さない
      if (file !== params.crt.preset) params.crt.params = {};
      params.crt.preset = file;
      params.crt.enabled = true;
    }
  }

  function crtValue(p: ShaderParam) {
    return params?.crt.params[p.id] ?? p.initial;
  }

  function setCrtValue(p: ShaderParam, v: number | null) {
    if (!params) return;
    if (v === null || Math.abs(v - p.initial) < 1e-6) delete params.crt.params[p.id];
    else params.crt.params[p.id] = v;
  }

  // 今のプリセットのパラメータ (min = max は見出し)。絞り込み中は見出しを省く
  let crtVisible = $derived.by(() => {
    const ps = crtInfo && params && crtInfo.preset === params.crt.preset ? crtInfo.params : [];
    const q = crtFilter.trim().toLowerCase();
    // パネル全体の検索でシェーダーパラメータに一致があればそれだけを出す
    const global = crtHits.params;
    if (!q && global.size === 0) return ps;
    return ps.filter(
      (p) =>
        p.min !== p.max &&
        (!q || p.id.toLowerCase().includes(q) || p.description.toLowerCase().includes(q)) &&
        (global.size === 0 || global.has(p.id)),
    );
  });

  function applyPreset(preset: Preset) {
    // テレビ方式とテープのフォーマットはプリセットの一部なので引き継がない (指定がなければ既定の値)。
    // 引き継ぐと、DV や PAL のプリセットの後に別のプリセットを選んでも DV / PAL のまま残ってしまう
    if (!defaults) return;
    const standard = preset.diff.standard ?? defaults.standard;
    const format = preset.diff.tape?.format ?? defaults.tape.format;
    // 形式を切り替えるプリセットだけ、その形式に対応する搬送波・帯域などを先に適用する (FM モデルになる)。
    // 今の輝度モデルは引き継がない。引き継ぐと、直前に選んだプリセットによって見た目が変わってしまう
    const base = retarget(defaults, standard, format, preset.diff.tape?.format !== undefined);
    const crt = params ? $state.snapshot(params.crt) : null;
    const image = params ? $state.snapshot(params.image) : null;
    const sourceParams = params ? $state.snapshot(params.source) : null;
    const osd = params ? $state.snapshot(params.osd) : null;
    params = applyDiff(base, preset.diff);
    // ブラウン管の設定は表示環境、画像・映像入力の配置は入力の設定、OSD は自分で作ったものなので VHS のプリセットでは変えない
    if (osd && params) params.osd = osd;
    if (crt && params) params.crt = crt;
    if (image && params) params.image = image;
    if (sourceParams && params) params.source = sourceParams;
  }

  async function pickFont(path: string) {
    const file = await open({
      filters: [
        { name: t("dialog.font", "フォント"), extensions: ["ttf", "otf", "ttc", "otc"] },
        { name: t("dialog.all", "すべて"), extensions: ["*"] },
      ],
    });
    if (typeof file === "string" && params) setPath(params, path, file);
  }

  function pickBuiltinFont(path: string, font: string) {
    if (!params) return;
    setPath(params, path, font);
    if (path === "osd.font" && isKanjiRom(font)) params.osd.smoothing = "none";
  }

  // 選んだフォントが読めるか確認して名前を表示する
  const fontStatus = $state<Record<string, { text: string; error: boolean } | null>>({});
  function watchFont(path: string, value: () => { font: string; index: number }) {
    $effect(() => {
      const { font, index } = value();
      if (!isFontFile(font)) {
        fontStatus[path] = null;
        return;
      }
      let stale = false;
      invoke<string>("check_font", { path: font, index })
        .then((name) => !stale && (fontStatus[path] = { text: t("font.ok", "読み込み OK: {name}", { name: engineMessage(name) }), error: false }))
        .catch((e) => !stale && (fontStatus[path] = { text: t("font.fallback", "{error} (内蔵フォントで表示中)", { error: engineMessage(String(e)) }), error: true }));
      return () => {
        stale = true;
      };
    });
  }
  watchFont("osd.font", () => ({ font: params?.osd.font ?? "", index: params?.osd.font_index ?? 0 }));
  watchFont("decoder.caption_font", () => ({ font: params?.decoder.caption_font ?? "", index: 0 }));
  watchFont("decoder.teletext_font", () => ({ font: params?.decoder.teletext_font ?? "", index: 0 }));

  // 文字放送の番組かページを変えたら、隠された部分を隠した状態に戻す
  let teletextPage = "";
  $effect(() => {
    if (!params) return;
    const page = `${params.decoder.teletext_program}-${params.decoder.teletext_page}`;
    if (teletextPage && page !== teletextPage) params.decoder.teletext_reveal = false;
    teletextPage = page;
  });

  /** 値を変える。方式・フォーマット・テープ速度の切り替えは、それに合う値 (帯域・搬送波・電源周波数など) もまとめて合わせる */
  function setControl(path: string, v: unknown) {
    if (!params) return;
    if (path === "dvd.video") {
      // コーデックを変えると、目標ビットレートも規格の上限 (MPEG-1 1.856 / MPEG-2 9.8 Mbps) に合わせる
      if (v === "mpeg1" || v === "mpeg2") setDvdCodec(params, v);
    } else if (path === "standard" || path === "tape.format") {
      // $state のプロキシは structuredClone できないので、スナップショットを渡す
      const snap = $state.snapshot(params) as Params;
      setPath(snap, path, v);
      params = retarget(snap, snap.standard, snap.tape.format, path === "tape.format");
    } else if (path === "deck.tape_speed") {
      params = setTapeSpeed($state.snapshot(params) as Params, v as TapeSpeed);
    } else setPath(params, path, v);
  }

  /** かんたんモードのフォーマット切替 (つまみの位置を保ったまま、フォーマットの値を当てる) */
  function setSimpleFormat(format: TapeFormat) {
    if (!params || !defaults) return;
    const values = macroValues(params, macroBase(defaults, params));
    params = setTapeFormat($state.snapshot(params) as Params, defaults, format, values);
  }

  /** かんたんモードのテープ速度切替 (つまみの位置は保つ) */
  function setSimpleSpeed(speed: TapeSpeed) {
    if (!params || !defaults) return;
    const values = macroValues(params, macroBase(defaults, params));
    params = setSpeed($state.snapshot(params) as Params, defaults, speed, values);
  }

  /** かんたんモードの方式切替 (方式で変わる値だけ) */
  function setSimpleStandard(standard: Standard) {
    if (!params) return;
    params = setStandard($state.snapshot(params) as Params, standard);
  }

  // ---- OSD エディタ ----
  let osdOpen = $state(false);
  let osdEditor: OsdEditor | undefined = $state();
  function openOsdEditor() {
    if (!params) return;
    params.osd.enabled = true;
    osdOpen = true;
  }
  /** 今の経路の映像の形 (エンジンの `source_aspect` と同じ決め方) */
  let osdShape = $derived.by(() => {
    const hd = !!params && (params.muse.enabled || params.wvhs.enabled);
    const wide = hd || (!!params && params.dvd.enabled && !params.ld.enabled && !params.ced.enabled && params.dvd.aspect === "sixteen_nine");
    const { screen_aspect: screen, aspect_mode: mode } = params?.output ?? {};
    const other = screen === (wide ? "four_three" : "sixteen_nine");
    const placement: "" | "pillarbox" | "letterbox" | "crop-x" | "crop-y" =
      !other || mode === "stretch" ? "" : mode === "fit" ? (wide ? "letterbox" : "pillarbox") : wide ? "crop-x" : "crop-y";
    return { hd, wide, placement };
  });
  let osdWarning = $derived(params && !params.osd.enabled ? t("osdEd.warn.disabled", "「OSD を表示」が切れている") : "");

  // イマーシブモード: UI を隠して全画面にし、デッキのメニュー表示 (映像信号に重畳) で操作する
  let immersive = $state(false);
  /** イマーシブモードでなくても、デッキの状態表示 (動作・カウンタ・REC) を映像に重ねる */
  const DECK_OSD_KEY = "vhs-deck-osd";
  let deckOsd = $state<boolean>(
    (() => {
      try {
        return localStorage.getItem(DECK_OSD_KEY) === "1";
      } catch {
        return false;
      }
    })(),
  );
  $effect(() => {
    try {
      localStorage.setItem(DECK_OSD_KEY, deckOsd ? "1" : "0");
    } catch {}
  });
  async function setImmersive(on: boolean) {
    immersive = on;
    try {
      await getCurrentWindow().setFullscreen(on);
    } catch (e) {
      console.error(e);
    }
  }

  /** キーを横取りしてはいけない要素 (文字入力・ボタンなど) の上にいる */
  function onControl(target: EventTarget | null) {
    const el = target as HTMLElement | null;
    return !!el?.closest?.("input, textarea, select, button, a, summary, [contenteditable='true']");
  }

  function onGlobalKey(e: KeyboardEvent) {
    // イマーシブ中のキーは Immersive が、OSD エディタを開いているときはエディタが受ける
    if (immersive || osdOpen || signalPath || helpOpen || e.defaultPrevented) return;
    if (e.key === "F11") {
      e.preventDefault();
      setImmersive(true);
    } else if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      searchBox?.focus();
      searchBox?.select();
    } else if (
      (e.key === " " || e.code === "Space") &&
      !e.repeat &&
      !e.isComposing &&
      !onControl(e.target)
    ) {
      // Space で再生 / 一時停止 (動画ファイルを開いているときだけ)
      if (playback?.duration == null) return;
      e.preventDefault();
      togglePlayback();
    } else if (
      e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && !e.repeat &&
      (e.key === "ArrowRight" || e.key === "ArrowLeft") &&
      playback?.duration != null && canSearch && !onControl(e.target)
    ) {
      e.preventDefault();
      toggleSearch(e.key === "ArrowRight" ? "cue" : "review");
    }
  }

  function newSeed() {
    if (params) params.seed = Math.floor(Math.random() * 2 ** 31);
  }

  onMount(() => {
    let alive = true;
    let lastId = 0;
    const ctx = canvas.getContext("2d")!;
    canvasEl = canvas;

    // 新しいフレームがあれば取得して描画する (描画周期に合わせたプル型)
    const loop = async () => {
      while (alive) {
        try {
          const buf = await invoke<ArrayBuffer>("get_frame", { after: lastId });
          if (buf.byteLength > 24) {
            const view = new DataView(buf);
            lastId = Number(view.getBigUint64(0, true));
            const w = view.getUint32(8, true);
            const h = view.getUint32(12, true);
            const aw = view.getUint32(16, true);
            const ah = view.getUint32(20, true);
            if (canvas.width !== w || canvas.height !== h) {
              canvas.width = w;
              canvas.height = h;
            }
            // 表示の縦横比はバックエンドが決める (16:9 の DVD・4:3 のレターボックスなど)
            screenAspect = aw > 0 && ah > 0 ? `${aw} / ${ah}` : "4 / 3";
            const px = new Uint8ClampedArray(buf, 24, w * h * 4);
            ctx.putImageData(new ImageData(px, w, h), 0, 0);
            // CRT シェーダーを掛けたときは元の画像が後ろに付いている。スコープは元の画像で見る
            const rawAt = 24 + w * h * 4;
            if (buf.byteLength > rawAt + 8) {
              const rw = view.getUint32(rawAt, true);
              const rh = view.getUint32(rawAt + 4, true);
              const raw = new Uint8ClampedArray(buf, rawAt + 8, rw * rh * 4);
              scopes?.push(raw, rw, rh);
              osdEditor?.push(raw, rw, rh);
            } else {
              scopes?.push(px, w, h);
              osdEditor?.push(px, w, h);
            }
          }
        } catch (e) {
          console.error(e);
        }
        await new Promise((r) => requestAnimationFrame(r));
      }
    };
    loop();

    // シークバーを滑らかに動かすため、再生位置だけ短い周期で取る
    const playTimer = setInterval(async () => {
      try {
        playback = await invoke<PlaybackInfo>("get_playback");
      } catch {}
    }, 100);

    // CRT シェーダーは画面上の実画素数で描く (マスクやスキャンラインを拡大縮小でつぶさないため)
    let lastVh = 0;
    const ro = new ResizeObserver(() => {
      const vh = Math.round(canvas.getBoundingClientRect().height * devicePixelRatio);
      if (vh > 0 && vh !== lastVh) {
        lastVh = vh;
        invoke("set_viewport", { height: vh });
      }
    });
    ro.observe(canvas);

    const unlisten = listen<ExportProgress>("export-progress", (e) => {
      exporting = e.payload;
      if (e.payload.finished) {
        message = e.payload.error ? t("error.exportFailed", "書き出し失敗: {error}", { error: engineMessage(e.payload.error) }) : t("error.exportDone", "書き出しが完了しました");
        exporting = null;
      }
    });

    // ファイルのドラッグアンドドロップ (複数なら先頭だけを開く)
    const unlistenDrop = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type === "enter") dropping = payload.paths.length > 0;
      else if (payload.type === "leave") dropping = false;
      else if (payload.type === "drop") {
        dropping = false;
        if (payload.paths.length > 0) openPath(payload.paths[0]);
      }
    });

    (async () => {
      // 起動時の表示モード (コマンドラインの --simple / --detail)。指定がなければ最後に選んだモード
      const mode = await invoke<string | null>("startup_mode").catch(() => null);
      if (mode === "simple") simpleMode = true;
      else if (mode === "detail") simpleMode = false;
      defaults = await invoke<Params>("default_params");
      params = await invoke<Params>("get_params");
      await refreshCameras().catch((e) => (message = String(e)));
    })().catch((e) => (message = String(e)));

    return () => {
      alive = false;
      clearInterval(playTimer);
      ro.disconnect();
      unlisten.then((f) => f());
      unlistenDrop.then((f) => f());
    };
  });

  async function pollStats() {
    try {
      const s = await invoke<Stats>("get_stats");
      stats = s;
      samplePerformance(s);
      if (s.crt_version !== crtVersion) {
        crtVersion = s.crt_version;
        crtInfo = await invoke<CrtInfo>("get_crt_info");
      }
    } catch (e) {
      console.error(e);
    }
  }

  // パフォーマンスの取得間隔はグラフメニューで選ぶ。エンジン側の統計の更新間隔も合わせる
  $effect(() => {
    const interval = perfIntervalMs;
    invoke("set_stats_interval", { ms: interval }).catch((e) => console.error(e));
    pollStats();
    const id = setInterval(pollStats, interval);
    return () => clearInterval(id);
  });

  function fmt(v: number, step: number) {
    const d = step >= 1 ? 0 : Math.min(4, Math.ceil(-Math.log10(step)));
    // Shift の微調整 (刻みの 1/10) で出る桁は、あれば表示する
    const f = v.toFixed(d + 1);
    return f.endsWith("0") ? v.toFixed(d) : f;
  }
</script>

<svelte:window onkeydown={onGlobalKey} />
<!-- ブラウザでは Esc などで先に全画面を抜ける -->
<svelte:document onfullscreenchange={() => WEB && !document.fullscreenElement && (immersive = false)} />

{#snippet label(text: string, hit: SearchResult | undefined)}
  {#each segments(text, hit?.labelHits ?? []) as seg}{#if seg.hit}<mark>{seg.t}</mark>{:else}{seg.t}{/if}{/each}
{/snippet}

{#snippet ndiHelp(error: string)}
  <div class="empty wrap">{engineMessage(error)}</div>
  <button class="item" onclick={() => run(() => openUrl("https://ndi.video/tools/"))}>{t("feeds.ndi.get", "NDI Tools の入手先を開く (ランタイムを含む)")}</button>
{/snippet}

<Tooltip />

{#if WEB && helpOpen}<HelpCard bind:skip={helpSkip} onclose={closeHelp} />{/if}

{#if dropping}
  <div class="drop-overlay">{WEB ? t("web.drop", "ドロップして動画を開く") : t("drop.hint", "ドロップして動画・画像・取り込んだ信号を開く")}</div>
{/if}

<!-- OSD の編集中は、編集する画面に重ならないように状態表示を出さない -->
{#if (immersive || (deckOsd && !osdOpen)) && params}
  <Immersive
    interactive={immersive}
    {params}
    {defaults}
    source={stats?.source ?? ""}
    {playback}
    {canSearch}
    recording={!!stats?.recording}
    {message}
    {cameras}
    bind:camera
    actions={{
      openPattern: () => openPattern("pattern"),
      openSmpte: () => openPattern("smpte"),
      openEbu: () => openPattern("ebu"),
      openCamera,
      openFile,
      refreshCameras: () => run(refreshCameras),
      toggleRecording,
      setTapeMode,
      restart: () => seekTo(0),
      applyPreset,
      setControl,
      exit: () => setImmersive(false),
    }}
  />
{/if}

<main class:immersive class:simple={simpleMode} inert={osdOpen || !!signalPath}>
  <section class="stage">
    <div class="toolbar">
      <div class="mode-switch" role="group" aria-label={t("mode.title", "表示モード")}>
        <button class:on={simpleMode} aria-pressed={simpleMode} onclick={() => (simpleMode = true)} data-tip={t("mode.title", "表示モード")}>
          {t("mode.simple", "かんたん")}
        </button>
        <button class:on={!simpleMode} aria-pressed={!simpleMode} onclick={() => (simpleMode = false)} data-tip={t("mode.title", "表示モード")}>
          {t("mode.detail", "詳細")}
        </button>
      </div>
      <Menu label={t("toolbar.pattern", "テストパターン")} title={t("toolbar.pattern.title", "テストパターンを表示する")}>
        {#snippet children(close)}
          {#each PATTERNS as p (p.kind)}
            <button class="item" onclick={() => { close(); openPattern(p.kind); }}>{t(p.key, p.ja)}</button>
          {/each}
        {/snippet}
      </Menu>
      <Menu label={t("toolbar.camera", "カメラ")} title={t("toolbar.camera.title", "カメラを開く")}>
        {#snippet children(close)}
          <div class="head">
            {t("camera.heading", "カメラ")}
            <button class="small" onclick={() => run(refreshCameras)} data-tip={t("camera.refresh", "カメラ一覧を更新")} aria-label={t("camera.refresh", "カメラ一覧を更新")}><Icon name="refresh" /></button>
          </div>
          <div class="list">
            {#each cameras as c (c)}
              <button class="item" class:current={c === camera} data-tip={c} data-tip-plain onclick={() => { camera = c; close(); openCamera(); }}>{c}</button>
            {:else}
              <div class="empty">{t("camera.empty", "カメラが見つかりません")}</div>
            {/each}
          </div>
          {#if !WEB}
          <div class="sep"></div>
          <label class="field">{t("camera.interpolation", "補間方式")}
            <select bind:value={cameraScaling} data-tip={t("camera.interpolation.title", "カメラの拡大・縮小の補間方式")}>
              {#each SCALINGS as m (m.value)}<option value={m.value}>{m.label}</option>{/each}
            </select>
          </label>
          {/if}
        {/snippet}
      </Menu>
      {#if !WEB}
      <Menu label={t("toolbar.window", "ウィンドウ")} title={t("toolbar.window.title", "ウィンドウをキャプチャする")} onopen={refreshWindows}>
        {#snippet children(close)}
          <div class="head">
            {windowsLoading ? t("window.searching", "ウィンドウを探しています…") : t("window.heading", "ウィンドウ")}
            <button class="small" onclick={refreshWindows} data-tip={t("window.refresh", "ウィンドウ一覧を更新")} aria-label={t("window.refresh", "ウィンドウ一覧を更新")}><Icon name="refresh" /></button>
          </div>
          <div class="list">
            {#each windows as w, i (i)}
              <button class="item" class:current={w.title === windowTitle} data-tip={w.title} data-tip-plain onclick={() => { close(); openWindow(w.title, w.hwnd); }}>
                <span class="title">{w.title}</span><span class="sub">{w.width}×{w.height}</span>
              </button>
            {:else}
              {#if !windowsLoading}<div class="empty">{t("window.empty", "キャプチャできるウィンドウがありません")}</div>{/if}
            {/each}
          </div>
          <div class="sep"></div>
          {#if !IS_MAC}
          <label class="field" data-tip={t("window.audio.title", "ウィンドウのアプリ (と子プロセス) の音声を取り込み、テープの音声処理に通して録画にも入れる")}>
            <input type="checkbox" bind:checked={windowAudio} /> {t("window.audio", "音声も取り込む")}
          </label>
          {#if windowAudio}
            <label class="field" data-tip={t("window.monitor.title", "処理した音声を既定の出力デバイスで鳴らす。元の音と重なるときは、アプリの出力先を別のデバイスにするか、こちらを切る")}>
              <input type="checkbox" bind:checked={windowMonitor} /> {t("window.monitor", "処理した音をスピーカーで鳴らす")}
            </label>
            {#if windowMonitor}
              <label class="field" data-tip={t("window.volume.title", "スピーカーの音量。録画の音声には掛からない")}>
                {t("window.volume", "モニター音量")}
                <input class="volume" type="range" min="0" max="1" step="0.01" bind:value={monitorVolume} aria-label={t("window.volume", "モニター音量")} />
              </label>
            {/if}
          {/if}
          {/if}
          <label class="field"><input type="checkbox" bind:checked={windowCrop} /> {t("window.crop", "範囲を切り抜く")}</label>
          {#if windowCrop}
            <div class="field crop">
              <label>{t("window.cropX", "X")} <input class="crop-num" type="number" min="0" bind:value={windowCropX} /></label>
              <label>{t("window.cropY", "Y")} <input class="crop-num" type="number" min="0" bind:value={windowCropY} /></label>
              <label>{t("window.cropWidth", "幅")} <input class="crop-num" type="number" min="1" bind:value={windowCropWidth} /></label>
              <label>{t("window.cropHeight", "高さ")} <input class="crop-num" type="number" min="1" bind:value={windowCropHeight} /></label>
            </div>
          {/if}
          <label class="field">{t("window.interpolation", "補間方式")}
            <select bind:value={windowScaling} data-tip={t("window.interpolation.title", "ウィンドウキャプチャの拡大・縮小の補間方式")}>
              {#each SCALINGS as m (m.value)}<option value={m.value}>{m.label}</option>{/each}
            </select>
          </label>
          {#if windowTitle}
            <button class="item" onclick={() => { close(); openWindow(); }} data-tip={t("window.reopen.title", "今の設定で開き直す")}>
              {t("window.reopen", "「{title}」を開き直す", { title: windowTitle })}
            </button>
          {/if}
        {/snippet}
      </Menu>
      {/if}
      {#if !WEB}
      <Menu label="NDI / Spout" title={t("toolbar.feeds.title", "NDI (ネットワーク) か Spout (同じ PC のアプリ) の映像を入力にする")} onopen={refreshFeeds}>
        {#snippet children(close)}
          <div class="head">
            NDI
            <button class="small" onclick={refreshFeeds} data-tip={t("feeds.refresh", "一覧を更新")} aria-label={t("feeds.refresh", "一覧を更新")}><Icon name="refresh" /></button>
          </div>
          <div class="list">
            {#each ndiSources as n (n)}
              <button class="item" class:current={stats?.source === `NDI: ${n}`} data-tip={n} data-tip-plain onclick={() => { close(); openNdi(n); }}>{n}</button>
            {:else}
              {#if ndiError}
                {@render ndiHelp(ndiError)}
              {:else}
                <div class="empty">{feedsLoading ? t("feeds.searching", "探しています…") : t("feeds.ndi.empty", "NDI のソースが見つかりません")}</div>
              {/if}
            {/each}
          </div>
          {#if !ndiError}
            <label class="field" data-tip={t("feeds.audio.title", "NDI の音声を取り込み、テープの音声処理に通して録画にも入れる")}>
              <input type="checkbox" bind:checked={ndiAudio} /> {t("window.audio", "音声も取り込む")}
            </label>
            {#if ndiAudio}
              <label class="field" data-tip={t("feeds.monitor.title", "処理した音声を既定の出力デバイスで鳴らす")}>
                <input type="checkbox" bind:checked={ndiMonitor} /> {t("window.monitor", "処理した音をスピーカーで鳴らす")}
              </label>
            {/if}
          {/if}
          {#if spoutSenders}
            <div class="sep"></div>
            <div class="head">Spout</div>
            <div class="list">
              {#each spoutSenders as s (s.name)}
                <button class="item" class:current={stats?.source === `Spout: ${s.name}`} data-tip={s.name} data-tip-plain onclick={() => { close(); openSpout(s.name); }}>
                  <span class="title">{s.name}</span><span class="sub">{s.width}×{s.height}</span>
                </button>
              {:else}
                <div class="empty">{t("feeds.spout.empty", "Spout で送信中のアプリがありません")}</div>
              {/each}
            </div>
          {/if}
          <div class="sep"></div>
          <label class="field">{t("window.interpolation", "補間方式")}
            <select bind:value={feedScaling} data-tip={t("feeds.interpolation.title", "NDI / Spout の拡大・縮小の補間方式")}>
              {#each SCALINGS as m (m.value)}<option value={m.value}>{m.label}</option>{/each}
            </select>
          </label>
        {/snippet}
      </Menu>
      {/if}
      <Menu label={t("toolbar.settings", "設定")} title={WEB ? t("web.settings.title", "デッキの状態表示、グラフの表示・更新間隔") : t("toolbar.settings.title", "デッキの状態表示、グラフの表示・更新間隔、ffmpeg の場所")} onopen={WEB ? undefined : refreshFfmpeg}>
        {#snippet children(close)}
          <div class="head">{t("settings.display", "画面表示")}</div>
          <label class="field" data-tip={t("settings.deckOsd.title", "イマーシブモードで出る、デッキの動作 (再生・停止など)・カウンタ・REC の表示を、通常の画面でも映像に重ねる。録画にも映る。メニューの操作はイマーシブモードだけ")}>
            <input type="checkbox" bind:checked={deckOsd} /> {t("settings.deckOsd", "通常の画面でもデッキの OSD を表示")}
          </label>
          <div class="sep"></div>
          <div class="head">{t("graph.heading", "パフォーマンス")}</div>
          <button
            class="item"
            class:current={panelTab === "perf"}
            data-tip={t("graph.history.title", "処理時間の推移を画面下のパネルに表示する")}
            onclick={() => {
              close();
              panelTab = panelTab === "perf" ? null : "perf";
            }}
          >
            {t("graph.history", "時系列を表示")}
            {#if panelTab === "perf"}<span class="sub"><Icon name="check" size="1em" /></span>{/if}
          </button>
          <div class="sep"></div>
          <label class="field" data-tip={t("graph.interval.title", "パフォーマンス値と時系列を取得する間隔")}>
            {t("graph.interval", "更新間隔")}
            <select
              value={perfIntervalMs}
              onchange={(e) => (perfIntervalMs = Number((e.target as HTMLSelectElement).value))}
            >
              {#each PERF_INTERVALS as ms (ms)}<option value={ms}>{ms >= 1000 ? `${ms / 1000} s` : `${ms} ms`}</option>{/each}
            </select>
          </label>
          {#if !WEB}
          <div class="sep"></div>
          <div class="head">ffmpeg</div>
          <div class="field ffmpeg-path" data-tip={t("settings.ffmpeg.title", "カメラ・動画の読み込みと録画・書き出しに使う ffmpeg。既定はアプリに内蔵のもので、内蔵が無いときは PATH 上の ffmpeg を使う")}>
            <span class="ffmpeg-active">{ffmpegInfo?.custom ? t("settings.ffmpeg.custom", "指定したパス") : ffmpegInfo?.bundled ? t("settings.ffmpeg.bundled", "内蔵 (既定)") : t("settings.ffmpeg.path", "PATH 上の ffmpeg")}</span>
            <code>{ffmpegInfo?.active ?? ""}</code>
          </div>
          <button class="item" onclick={chooseFfmpeg}>{t("settings.ffmpeg.choose", "ffmpeg を選ぶ…")}</button>
          {#if ffmpegInfo?.custom}
            <button class="item" onclick={resetFfmpeg}>{t("settings.ffmpeg.reset", "既定に戻す")}</button>
          {/if}
          <label class="field" data-tip={t("settings.codec.title", "録画・書き出しの映像コーデック。内蔵の ffmpeg は LGPL 版で libx264 を含まないので、H.264 は GPL 版の ffmpeg を選んだときだけ使える")}>
            {t("settings.codec", "映像コーデック")}
            <select value={videoCodec} onchange={(e) => setVideoCodec((e.target as HTMLSelectElement).value as "av1" | "h264")}>
              <option value="av1">AV1</option>
              <option value="h264" disabled={ffmpegInfo != null && !ffmpegInfo.h264}>H.264 (libx264){ffmpegInfo && !ffmpegInfo.h264 ? t("settings.codec.unavailable", " — この ffmpeg には無い") : ""}</option>
            </select>
          </label>
          {/if}
        {/snippet}
      </Menu>
      <button onclick={openFile}>{t("toolbar.openFile", "ファイルを開く…")}</button>
      {#if !WEB}
      <button onclick={openSignal} data-tip={t("toolbar.openSignal.title", "コンポジット映像やテープ・LaserDisc の RF を取り込んだファイル (.s8、.flac、.tbc など) を復号して映す")}>{t("toolbar.openSignal", "信号を開く…")}</button>
      {/if}
      <span class="spacer"></span>
      <label class="lang" data-tip={t("language.title", "表示言語。最初は OS の言語に合わせる")}>
        <select
          value={i18n.preference}
          onchange={(e) => i18n.setPreference((e.target as HTMLSelectElement).value as "auto" | "ja" | "en")}
          aria-label={t("language.label", "言語")}
        >
          <option value="auto">{t("language.auto", "自動 (OS)")}</option>
          <option value="ja">日本語</option>
          <option value="en">English</option>
        </select>
      </label>
      {#if !WEB}
      <Menu
        label={outputs.length ? t("toolbar.outputOn", "送信中") : t("toolbar.output", "外部出力")}
        title={t("toolbar.output.title", "処理した映像を NDI / Spout でほかのアプリへ送る")}
        onopen={() => { run(refreshOutputs); refreshFeeds(); }}
      >
        {#snippet children()}
          {#each [["ndi", "NDI"], ["spout", "Spout"]] as const as [kind, label] (kind)}
            {@const on = outputs.find((o) => o.kind === kind)}
            {#if kind === "ndi" || spoutSenders}
              <label class="field" data-tip={kind === "ndi" ? t("output.ndi.title", "ネットワークへ映像と音声を送る") : t("output.spout.title", "同じ PC のアプリへ映像を送る (音声はなし)")}>
                <input type="checkbox" checked={!!on} disabled={kind === "ndi" && !!ndiError && !on} onchange={() => toggleOutput(kind)} />
                {label}
                {#if on}<span class="sub">{on.name}</span>{/if}
              </label>
            {/if}
          {/each}
          {#if ndiError}{@render ndiHelp(ndiError)}{/if}
          <div class="sep"></div>
          <label class="field" data-tip={t("output.locked", "送信を止めると変えられます")}>{t("output.name", "名前")}
            <input type="text" maxlength="60" bind:value={outputPrefs.name} disabled={outputs.length > 0} />
          </label>
          <label class="field" data-tip={t("output.square.title", "画素の縦横比を見ない受け手でも正しい形に見えるように、幅だけを直して送る (NTSC の 754×480 は 640×480)。切ると処理したままの画素で送る")}>
            <input type="checkbox" bind:checked={outputPrefs.square} disabled={outputs.length > 0} /> {t("output.square", "正方画素に直す")}
          </label>
        {/snippet}
      </Menu>
      <button class:rec={!!stats?.recording} onclick={toggleRecording} data-tip={t("toolbar.record.title", "いまプレビューに映っている映像 (カメラ・ウィンドウ・再生中の動画) をリアルタイムで録画する")}>
        <Icon name={stats?.recording ? "stop" : "fiber_manual_record"} />
        {stats?.recording ? t("toolbar.stop", "録画停止") : t("toolbar.record", "録画")}
      </button>
      {/if}
      <button onclick={startExport} disabled={!!exporting} data-tip={t("toolbar.export.title", "既存の動画ファイルを選び、全フレームに劣化処理を掛けて別ファイルに書き出す (リアルタイムではなく、プレビューとは独立して処理)。映っている映像をそのまま録るなら「録画」")}>{t("toolbar.export", "動画を書き出し…")}</button>
      <button onclick={openOsdEditor} disabled={!params} data-tip={t("toolbar.osd.title", "映像の上で、画面表示 (OSD) の文字・メーター・ドット絵を編集する")}>{t("toolbar.osd", "OSD を編集…")}</button>
      <button onclick={() => setImmersive(true)} data-tip={t("toolbar.immersive.title", "UI を隠して全画面にし、デッキのメニュー表示 (OSD) で操作する (F11)")}>{t("toolbar.immersive", "イマーシブ")}</button>
      {#if WEB}<button onclick={() => (helpOpen = true)}>{t("web.help", "ヘルプ")}</button>{/if}
    </div>

    <div class="screen">
      <canvas bind:this={canvas} width="754" height="480" style:--ar={screenAspect}></canvas>
      <ScopeOverlay target={canvasEl} hidden={immersive} />
      {#if WEB && !params && !message}<p class="loading" role="status">{t("simple.loading", "読み込み中…")}</p>{/if}
      {#if exporting}
        <div class="export-overlay">
          <div class="export-title">{t("export.overlay.title", "動画を書き出し中…")}</div>
          <progress max="100" value={exporting.total ? Math.min(100, (exporting.done / exporting.total) * 100) : undefined}></progress>
          <div class="export-detail">
            {#if exporting.total}{((exporting.done / exporting.total) * 100).toFixed(0)}% ({exporting.done} / {exporting.total} fields){:else}{exporting.done} fields{/if}
          </div>
          <button onclick={() => invoke("cancel_export")}>{t("status.cancel", "中止")}</button>
        </div>
      {/if}
    </div>

    {#if params?.osd.enabled}<OsdCues pages={params.osd.pages} />{/if}
    {#if playback?.duration != null}
      <div class="playbar">
        <button class="small" onclick={() => seekTo(0)} data-tip={t("playback.restart", "先頭から再生")} aria-label={t("playback.restart", "先頭から再生")}><Icon name="skip_previous" /></button>
        {#snippet search(mode: TapeMode, icon: "fast_rewind" | "fast_forward", label: string)}
          <span data-tip={canSearch ? label : t("playback.trickOff", "映像がアナログの VHS テープを通るときに使えます")}>
            <button
              class="small"
              class:on={playback?.mode === mode}
              disabled={!canSearch}
              onclick={() => toggleSearch(mode)}
              aria-label={label}
              aria-pressed={playback?.mode === mode}
            ><Icon name={icon} /></button>
          </span>
        {/snippet}
        {#if !WEB}{@render search("review", "fast_rewind", t("playback.review", "映像を見ながら巻き戻し (Shift+←)"))}{/if}
        <button
          class="small"
          onclick={togglePlayback}
          data-tip={`${playback.mode === "play" ? t("playback.pause", "一時停止") : t("playback.play", "再生")} (Space)`}
          aria-label={playback.mode === "play" ? t("playback.pause", "一時停止") : t("playback.play", "再生")}
        ><Icon name={playback.mode === "play" ? "pause" : "play_arrow"} /></button>
        <button
          class="small"
          class:on={playback.mode === "stop"}
          onclick={() => setTapeMode("stop")}
          data-tip={t("playback.stop", "停止")}
          aria-label={t("playback.stop", "停止")}
          aria-pressed={playback.mode === "stop"}
        ><Icon name="stop" /></button>
        {#if !WEB}{@render search("cue", "fast_forward", t("playback.cue", "映像を見ながら早送り (Shift+→)"))}{/if}
        <input
          class="seek"
          type="range"
          min="0"
          max={playback.duration}
          step="0.05"
          value={seekPos ?? playback.position}
          aria-label={t("playback.seek", "再生位置")}
          oninput={(e) => (seekPos = Number((e.target as HTMLInputElement).value))}
          onchange={(e) => seekTo(Number((e.target as HTMLInputElement).value))}
        />
        <span class="time">{fmtTime(seekPos ?? playback.position)} / {fmtTime(playback.duration)}</span>
        {#if !WEB}
        <label class="volume" data-tip={t("playback.volume.title", "スピーカーの音量。録画・書き出しの音声には掛からない")}>
          <span>{t("playback.volume", "音量")}</span>
          <input type="range" min="0" max="1" step="0.01" bind:value={monitorVolume} aria-label={t("playback.volume", "音量")} />
        </label>
        {/if}
      </div>
    {/if}

    <div class="panels">
      <div class="tabs" role="tablist">
        {#each PANEL_TABS as tab (tab.id)}
          <button
            role="tab"
            class:on={panelTab === tab.id}
            aria-selected={panelTab === tab.id}
            data-tip={t(tab.title, tab.titleJa)}
            onclick={() => (panelTab = panelTab === tab.id ? null : tab.id)}>{t(tab.label, tab.ja)}</button
          >
        {/each}
        {#if panelTab}
          <button class="tab-close" onclick={() => (panelTab = null)} data-tip={t("panel.close", "パネルを閉じる")} aria-label={t("panel.close", "パネルを閉じる")}><Icon name="expand_more" /></button>
        {/if}
      </div>
      <Scopes bind:this={scopes} standard={params?.standard ?? "ntsc"} open={panelTab === "scopes"} />
      <Oscilloscope standard={params?.standard ?? "ntsc"} open={panelTab === "osc"} />
      <AudioScope open={panelTab === "audio"} />
      <SyncView standard={params?.standard ?? "ntsc"} open={panelTab === "sync"} />
      <PerformanceHistory samples={perfHistory} budget={fieldBudgetMs} labels={perfLabels} open={panelTab === "perf"} />
      <DebugConsole open={panelTab === "debug"} />
    </div>

    <div class="status">
      <span>{sourceName(stats?.source ?? "…")}</span>
      {#if stats?.signal && stats.signal.lines < 0.8}<span class="over-budget-text">{t("status.signal.lost", "同期が外れています ({pct} %)", { pct: Math.round(stats.signal.lines * 100) })}</span>{/if}
      {#if stats}
        {#if stats.muse}
          <span data-tip={t("status.switch.title", "入力のフレーム数と、ハイビジョンの経路で処理できたフレーム数 (処理が追いつかないと入力より少ない)")}>
            {[params?.muse.enabled ? t("status.muse", "MUSE ({gpu})", { gpu: stats.muse_gpu ? "GPU" : "CPU" }) : "", params?.wvhs.enabled ? t("status.wvhs", "W-VHS") : "", params?.dvd.enabled ? t("status.dvd", "DVD-Video ({codec})", { codec: params?.dvd.video === "mpeg1" ? "MPEG-1" : "MPEG-2" }) : "", params?.vcd.enabled ? t("status.vcd", "Video CD") : ""]
              .filter(Boolean)
              .join(" → ")}
            {stats.muse_fps.toFixed(1)} / {stats.fields_per_sec.toFixed(1)} {t("status.frames", "frames/s")}
          </span>
        {:else}
          {#if stats.dvd}<span data-tip={t("status.dvd.title", "{codec} の符号化 → ディスク → 復号 → プレイヤー接続", { codec: params?.dvd.video === "mpeg1" ? "MPEG-1" : "MPEG-2" })}>DVD-Video ({params?.dvd.video === "mpeg1" ? "MPEG-1" : "MPEG-2"}{stats.dvd_gpu ? " / GPU" : ""})</span>{/if}
          {#if stats.ld}<span data-tip={t("status.ld.title", "CAV/CLV の読み出し → ビデオ FM → VBI → 欠陥 → 受像機")}>LaserDisc ({stats.ld_label}) · {stats.ld_dropouts} {t("status.ld.dropouts", "dropouts")}</span>{/if}
          {#if stats.ced}<span data-tip={t("status.ced.title", "溝 → 針 → 静電容量 → FM 復調 → プレイヤー → 受像機。再生時間 (分)、1 ライン前の信号に置き換えた割合、溝飛び (補正 / 発生)")}>CED ({t("status.ced.minutes", "{min} 分", { min: stats.ced_label })}) · {t("status.ced.substituted", "置き換え {pct}%", { pct: stats.ced_substituted.toFixed(1) })} · {t("status.ced.skips", "溝飛び {kicks}/{skips}", { kicks: stats.ced_kicks, skips: stats.ced_skips })}</span>{/if}
          {#if stats.vcd}<span data-tip={t("status.vcd.title", "MPEG-1 の符号化 → System 多重化 → CD-ROM XA セクター → 復号")}>Video CD (MPEG-1)</span>{/if}
          <span>{stats.fields_per_sec.toFixed(1)} {t("status.fields", "fields/s")}</span>
        {/if}
        <div class="perf-display">
          <span class="perf-summary">
            {t("status.processing", "処理 {ms} ms", { ms: (stats.camera_ms + stats.encode_ms + stats.tape_ms + stats.rf_ms + stats.decode_ms + stats.capture_ms).toFixed(2) })}
            ({stats.camera_ms > 0.01 ? `cam ${stats.camera_ms.toFixed(2)} / ` : ""}{stats.ld ? "ld" : stats.ced ? "ced" : stats.dvd ? "dvd" : stats.vcd ? "vcd" : "enc"} {stats.encode_ms.toFixed(2)} / tape {stats.tape_ms.toFixed(2)}{stats.rf_ms > 0.01
              ? ` / rf ${stats.rf_ms.toFixed(2)}`
              : ""} / dec {stats.decode_ms.toFixed(2)}{stats.capture_ms > 0.01 ? ` / cap ${stats.capture_ms.toFixed(2)}` : ""}{stats.crt_ms > 0.01
              ? ` / crt ${stats.crt_ms.toFixed(2)}`
              : ""})
          </span>
          <div
            class="perf-chart"
            data-tip={t("status.perf.title", "各区間は更新間隔あたりの 1 フィールド平均処理時間。上限は方式から換算した1フィールド分 ({ms} ms)。", { ms: fieldBudgetMs.toFixed(2) })}
            role="img"
            aria-label={t("status.perf.aria", "1フィールドの平均処理時間 {ms} ms、上限 {budget} ms", { ms: performanceTotalMs.toFixed(2), budget: fieldBudgetMs.toFixed(2) })}
          >
            <div class="perf-track" class:over-budget={performanceOverBudget}>
              {#each performanceSegments as segment (segment.key)}
                <span
                  class="perf-segment"
                  style:background={PERF_COLORS[segment.key]}
                  style={`flex: 0 0 ${(segment.ms / fieldBudgetMs) * 100}%`}
                  data-tip={`${segment.label}: ${segment.ms.toFixed(2)} ms`}
                  aria-hidden="true"
                ></span>
              {/each}
            </div>
            <span class="perf-total" class:over-budget-text={performanceOverBudget}>
              {performanceTotalMs.toFixed(2)} / {fieldBudgetMs.toFixed(2)} ms
            </span>
          </div>
        </div>
        {#if stats.codec_q != null && stats.codec_kbit != null}
          <span data-tip={t("status.codec.title", "キャプチャ圧縮の量子化スケールと直前フレームの符号量")}>
            {t("status.codec", "q {q} · {kbit} kbit/frame", { q: stats.codec_q.toFixed(1), kbit: stats.codec_kbit.toFixed(0) })}
          </span>
        {/if}
        {#if stats.recording}<span class="rec-label">{t("status.recording", "録画中: {path}", { path: stats.recording })}</span>{/if}
        {#if stats.error}<span class="err">{engineMessage(stats.error)}</span>{/if}
      {/if}
      {#if exporting}
        <span>
          {t("status.exporting", "書き出し中 {done}{total} fields", { done: exporting.done, total: exporting.total ? t("status.exporting.total", " / {total}", { total: exporting.total }) : "" })}
          {#if exporting.total}({((exporting.done / exporting.total) * 100).toFixed(0)}%){/if}
        </span>
        <button class="small" onclick={() => invoke("cancel_export")}>{t("status.cancel", "中止")}</button>
      {/if}
      {#if message}<span class="err">{engineMessage(message)}</span>{/if}
    </div>
  </section>

  <aside class="panel" class:simple={simpleMode}>
    {#if simpleMode}
      {#if params && defaults}
        <Simple
          {params}
          {defaults}
          source={stats?.source ?? ""}
          onPickFile={openFile}
          onOpenCamera={openCamera}
          onSetFormat={setSimpleFormat}
          onSetSpeed={setSimpleSpeed}
          onSetStandard={setSimpleStandard}
          onApplyPreset={applyPreset}
        />
      {:else}
        <p class="note">{t("simple.loading", "読み込み中…")}</p>
      {/if}
    {:else}
    <div class="presets">
      <PresetMenu categories={presetCategories} onapply={applyPreset} />
      {#if !WEB}
      <button onclick={loadPreset}>{t("preset.load", "読込")}</button>
      <button onclick={savePreset}>{t("preset.save", "保存")}</button>
      {/if}
    </div>
    {#if params}
      <div class="search">
        <input
          type="search"
          placeholder={t("search.placeholder", "パラメータを検索 (Ctrl+F)")}
          bind:this={searchBox}
          bind:value={paramQuery}
          oninput={onSearchInput}
          onkeydown={onSearchKey}
          data-tip={t("search.title", "名前・説明・パスで曖昧検索。空白区切りで AND。Enter で最初の一致へ、Esc で消去")}
        />
        {#if searching}<span class="count" class:none={matchCount === 0}>{t("search.count", "{n} 件", { n: matchCount })}</span>{/if}
      </div>
      {#if !searching}
        <details class="paths" open={isOpen("paths", true)} ontoggle={(e) => onToggle("paths", e)}>
          <summary>{t("pathSwitch.title", "経路の有効化")}</summary>
          <p class="note">{t("pathSwitch.note", "経路そのものをまとめて切り替える。下の各セクションのチェックと同じ値。")}</p>
          <div class="path-grid">
            {#each pathSwitches as c, i (c.path)}
              {#if i === 0 || pathSwitches[i - 1].alt !== c.alt}
                <p class="path-head">{c.alt ? t("pathSwitch.alt", "代替経路") : t("pathSwitch.chain", "VHS / NTSC の経路")}</p>
              {/if}
              {@const off = !isActive(params, c.path)}
              <label class="row check" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <input
                  type="checkbox"
                  disabled={off}
                  checked={getPath(params, c.path)}
                  onchange={(e) => setPath(params, c.path, (e.target as HTMLInputElement).checked)}
                />
                <span>{pLabel(c.path, c.label)}</span>
              </label>
            {/each}
          </div>
        </details>
      {/if}
      <div class="seed">
        <label for="seed">{t("seed.label", "シード")}</label>
        <input id="seed" type="number" bind:value={params.seed} />
        <button onclick={newSeed}>🎲</button>
      </div>
      {#each groups as g, gi}
        {@const hits = groupHits[gi]}
        <details
          open={isOpen(`g${gi}`, hits.size > 0)}
          ontoggle={(e) => onToggle(`g${gi}`, e)}
          class:nomatch={searching && hits.size === 0}
        >
          <summary>{pGroupTitle(g.title)}{#if searching && hits.size > 0}<span class="hits">{hits.size}</span>{/if}</summary>
          {#if g.note && !(searching && hits.size > 0)}<p class="note">{pGroupNote(g.title, g.note)}</p>{/if}
          {#each g.controls as c}
            {@const off = !isActive(params, c.path)}
            {@const hit = hits.get(c.path)}
            {#if shown(hits, c.path)}
            <div class="ctl" class:hit>
            {#if c.kind === "range"}
              <label class="row" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <span class="name">{@render label(pLabel(c.path, c.label), hit)}</span>
                <input
                  type="range"
                  use:numeric
                  disabled={off}
                  min={c.min}
                  max={c.max}
                  step={c.step}
                  value={getPath(params, c.path)}
                  oninput={(e) => setPath(params, c.path, Number((e.target as HTMLInputElement).value))}
                  ondblclick={() => defaults && setPath(params, c.path, getPath(defaults, c.path))}
                  data-tip={`${pHelp(c.path, help[c.path] ?? "")}\n${t("defaults.dblclick", "(ダブルクリックで既定値)")}`.trim()}
                />
                <span class="val">{fmt(getPath(params, c.path), c.step)}{c.unit ? ` ${pUnit(c.unit)}` : ""}</span>
              </label>
            {:else if c.kind === "bool"}
              <label class="row check" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <input
                  type="checkbox"
                  disabled={off}
                  checked={getPath(params, c.path)}
                  onchange={(e) => setPath(params, c.path, (e.target as HTMLInputElement).checked)}
                />
                <span>{@render label(pLabel(c.path, c.label), hit)}</span>
              </label>
            {:else if c.kind === "text"}
              <label class="row" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <span class="name">{@render label(pLabel(c.path, c.label), hit)}</span>
                <input
                  class="wide"
                  type="text"
                  disabled={off}
                  placeholder={c.placeholder}
                  value={getPath(params, c.path)}
                  onchange={(e) => setPath(params, c.path, (e.target as HTMLInputElement).value)}
                />
              </label>
              {#if c.presets}
                <label class="row" class:off>
                  <span class="name">{t("text.presets", "書式を一覧から選ぶ")}</span>
                  <select
                    disabled={off}
                    value={c.presets.some((o) => o.value === getPath(params, c.path)) ? getPath(params, c.path) : ""}
                    onchange={(e) => setPath(params, c.path, (e.target as HTMLSelectElement).value)}
                  >
                    <option value="" disabled>{t("text.custom", "自由入力")}</option>
                    {#each c.presets as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
                  </select>
                </label>
              {/if}
            {:else if c.kind === "color"}
              <label class="row" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <span class="name">{@render label(pLabel(c.path, c.label), hit)}</span>
                <input
                  type="color"
                  disabled={off}
                  value={getPath(params, c.path)}
                  oninput={(e) => setPath(params, c.path, (e.target as HTMLInputElement).value)}
                />
                <span class="val">{getPath(params, c.path)}</span>
              </label>
            {:else if c.kind === "font"}
              <div class="row" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <span class="name">{@render label(pLabel(c.path, c.label), hit)}</span>
                <select disabled={off} value={getPath(params, c.path)} onchange={(e) => pickBuiltinFont(c.path, e.currentTarget.value)}>
                  {#each BUILTIN_FONTS.filter((f) => f.value !== c.without) as f (f.value)}<option value={f.value}>{t(f.key, f.ja)}</option>{/each}
                  {#if isFontFile(getPath(params, c.path))}
                    <option value={getPath(params, c.path)}>{String(getPath(params, c.path)).replace(/^.*[\\/]/, "")}</option>
                  {/if}
                </select>
                {#if !WEB}
                <span class="btns">
                  <button class="small" disabled={off} onclick={() => pickFont(c.path)} data-tip={t("font.pick", "フォントファイルを選ぶ")} aria-label={t("font.pick", "フォントファイルを選ぶ")}><Icon name="more_horiz" /></button>
                </span>
                {/if}
              </div>
              {#if fontStatus[c.path] && !off}
                <p class="note" class:err={fontStatus[c.path]?.error}>{fontStatus[c.path]?.text}</p>
              {/if}
            {:else if c.path === "osd.markup"}
              <button class="open-osd" onclick={openOsdEditor}>{t("toolbar.osd", "OSD を編集…")}</button>
            {:else if c.kind === "markup"}
              <label class="stack" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <span class="name">{@render label(pLabel(c.path, c.label), hit)}</span>
                <textarea
                  rows="6"
                  disabled={off}
                  spellcheck="false"
                  value={getPath(params, c.path)}
                  oninput={(e) => setPath(params, c.path, (e.target as HTMLTextAreaElement).value)}
                  ondblclick={(e) => {
                    if (e.altKey && defaults) setPath(params, c.path, getPath(defaults, c.path));
                  }}
                  data-tip={`${pHelp(c.path, help[c.path] ?? "")}\n${t("crt.markup.tooltip", "(Alt+ダブルクリックで既定の内容に戻す)")}`.trim()}
                ></textarea>
              </label>
            {:else if c.kind === "eq"}
              <div class="stack" class:off>
                <span class="name" data-tip={pHelp(c.path, help[c.path] ?? "")}>{@render label(pLabel(c.path, c.label), hit)}</span>
                <LumaEq
                  bands={getPath(params, c.path)}
                  defaults={defaults ? getPath(defaults, c.path) : undefined}
                  standard={params.standard}
                  sharpness={params.tape.sharpness_db}
                  disabled={off}
                  onchange={(i, key, v) => setPath(params, `${c.path}.${i}.${key}`, v)}
                />
              </div>
            {:else}
              <label class="row" class:off data-tip={pHelp(c.path, help[c.path] ?? "")}>
                <span class="name">{@render label(pLabel(c.path, c.label), hit)}</span>
                <select
                  disabled={off}
                  value={getPath(params, c.path)}
                  onchange={(e) => setControl(c.path, (e.target as HTMLSelectElement).value)}
                >
                  {#each c.options as o}<option value={o.value}>{pOption(c.path, o.value, o.label)}</option>{/each}
                </select>
              </label>
            {/if}
            </div>
            {/if}
          {/each}
          {#if !WEB && g.title === "早送り・巻き戻し・スチル" && !searching}
            {@const off = !isActive(params, "deck.heads")}
            <div class="ctl">
              <label class="row check" class:off data-tip={t("deckSound.enabled.title", "デッキ本体の音 (カセットの挿入と排出、テープの装填、ドラム、走行、サーチ) をスピーカーから鳴らす。動画ファイルを VHS に通しているときだけ鳴る。プリセットには保存しない。")}>
                <input type="checkbox" disabled={off} bind:checked={deckSound.enabled} />
                <span>{t("deckSound.enabled", "デッキの動作音")}</span>
              </label>
            </div>
            <div class="ctl">
              <label class="row" class:off={off || !deckSound.enabled} data-tip={t("deckSound.volume.title", "スピーカーではモニター音量にも従う。録画と書き出しには、この音量のまま入る。")}>
                <span class="name">{t("deckSound.volume", "動作音の音量")}</span>
                <input type="range" use:numeric min="0" max="1" step="0.01" disabled={off || !deckSound.enabled} bind:value={deckSound.volume} ondblclick={() => (deckSound.volume = 0.5)} />
                <span class="val">{fmt(deckSound.volume, 0.01)}</span>
              </label>
            </div>
            <div class="ctl">
              <label class="row check" class:off={off || !deckSound.enabled} data-tip={t("deckSound.dull.title", "動作音にローパスフィルタを掛け、動画の声や音楽を聞き取りやすくする。動画の音声には掛からない。録画と書き出しに入れる動作音にも効く。")}>
                <input type="checkbox" disabled={off || !deckSound.enabled} bind:checked={deckSound.dull} />
                <span>{t("deckSound.dull", "動作音の高い音を抑える")}</span>
              </label>
            </div>
            <div class="ctl">
              <label class="row" class:off={off || !deckSound.enabled || !deckSound.dull} data-tip={t("deckSound.cutoff.title", "これより高い音を抑える (12 dB/oct)。下げるほどこもった小さな音になる。")}>
                <span class="name">{t("deckSound.cutoff", "抑え始める周波数 [Hz]")}</span>
                <input type="range" use:numeric min="200" max="8000" step="50" disabled={off || !deckSound.enabled || !deckSound.dull} bind:value={deckSound.cutoff} ondblclick={() => (deckSound.cutoff = 800)} />
                <span class="val">{fmt(deckSound.cutoff, 50)}</span>
              </label>
            </div>
            <div class="ctl">
              <label class="row check" class:off={off || !deckSound.enabled} data-tip={t("deckSound.wait.title", "動画を開いたときと停止から再生するときに、カセットの挿入音や装填音が終わってから映像を出す。オンだと再生の開始が最大で約 5.5 秒遅れる。待っているあいだに再生を押すと、すぐ始まる。")}>
                <input type="checkbox" disabled={off || !deckSound.enabled} bind:checked={deckSound.wait} />
                <span>{t("deckSound.wait", "動作音が終わるまで再生を待たせる")}</span>
              </label>
            </div>
            <div class="ctl">
              <label class="row check" class:off={off || !deckSound.enabled} data-tip={t("deckSound.record.title", "録画と書き出しの音声に動作音を混ぜる。録画では、録画を始めたときの設定が最後まで続く。コンポジット raw の書き出しには音声がないので入らない。")}>
                <input type="checkbox" disabled={off || !deckSound.enabled} bind:checked={deckSound.record} />
                <span>{t("deckSound.record", "録画と書き出しにも動作音を入れる")}</span>
              </label>
            </div>
            <div class="ctl">
              <label class="row check" class:off={off || !deckSound.enabled || !deckSound.record} data-tip={t("deckSound.exportInsert.title", "書き出す動画の前に、カセットを入れてテープを装填するまでの約 3 秒を足す。そのあいだの映像は停止中の画面 (ブルーバックか黒) になる。")}>
                <input type="checkbox" disabled={off || !deckSound.enabled || !deckSound.record} bind:checked={deckSound.export_insert} />
                <span>{t("deckSound.exportInsert", "書き出しをテープの挿入から始める")}</span>
              </label>
            </div>
          {/if}
        </details>
      {/each}

      {#if !WEB}
      {@const crtMatch = crtHits.rows.size + crtHits.params.size}
      <details
        open={isOpen("crt", crtMatch > 0)}
        ontoggle={(e) => onToggle("crt", e)}
        class:nomatch={searching && crtMatch === 0}
      >
        <summary>{crtTitle()}{#if searching && crtMatch > 0}<span class="hits">{crtMatch}</span>{/if}</summary>
        <p class="note" class:hidden={searching && crtMatch > 0}>
          {t("crt.note", "RetroArch の slang シェーダープリセット (.slangp) を最終出力に掛ける (例: RetroArch の shaders/shaders_slang/crt/crt-royale.slangp)。プレビューは画面の画素数、録画・書き出しは下の高さで描く。")}
        </p>
        <label class="row check" class:hit={crtHits.rows.has("enabled")}>
          <input type="checkbox" bind:checked={params.crt.enabled} />
          <span>{@render label(t("crt.enable", "シェーダーを掛ける"), crtHits.rows.get("enabled"))}</span>
        </label>
        <div class="row" class:hit={crtHits.rows.has("preset")}>
          <span class="name">{@render label(t("crt.preset", "プリセット"), crtHits.rows.get("preset"))}</span>
          <input
            type="text"
            placeholder={t("crt.noPreset", "未選択")}
            value={params.crt.preset}
            onchange={(e) => params && (params.crt.preset = (e.target as HTMLInputElement).value.trim())}
            data-tip={params.crt.preset} data-tip-plain
          />
          <span class="btns">
            <button class="small" onclick={pickCrtPreset} data-tip={t("crt.pick", ".slangp を選ぶ")} aria-label={t("crt.pick", ".slangp を選ぶ")}><Icon name="more_horiz" /></button>
            <button class="small" onclick={() => invoke("reload_crt")} data-tip={t("crt.reload", "シェーダーを読み直す")} aria-label={t("crt.reload", "シェーダーを読み直す")}><Icon name="refresh" /></button>
          </span>
        </div>
        <label class="row" class:off={!params.crt.enabled} class:hit={crtHits.rows.has("height")}>
          <span class="name">{@render label(t("crt.height", "録画・書き出しの高さ"), crtHits.rows.get("height"))}</span>
          <select bind:value={params.crt.height} disabled={!params.crt.enabled}>
            {#each CRT_HEIGHTS as h}<option value={h}>{Math.round((h * 4) / 3)}×{h}</option>{/each}
          </select>
        </label>
        {#if params.crt.enabled && params.crt.preset && crtInfo && crtInfo.preset === params.crt.preset}
          {#if crtInfo.loading}
            <p class="note">{t("crt.loading", "シェーダーを読み込み中…")}</p>
          {:else if crtInfo.error}
            <p class="note err">{engineMessage(crtInfo.error)}</p>
          {:else}
            <p class="note">{t("crt.gpu", "GPU: {gpu} · パラメータ {n} 個", { gpu: crtInfo.gpu ?? "?", n: crtInfo.params.filter((p) => p.min !== p.max).length })}</p>
          {/if}
        {/if}
        {#if crtVisible.length > 0 || crtFilter}
          <details open={isOpen("crt-params", crtHits.params.size > 0)} ontoggle={(e) => onToggle("crt-params", e)}>
            <summary>{t("crt.params", "シェーダーパラメータ")}{#if searching && crtHits.params.size > 0}<span class="hits">{crtHits.params.size}</span>{/if}</summary>
            <div class="crt-tools">
              <input type="search" placeholder={t("crt.filter", "絞り込み")} bind:value={crtFilter} />
              <button
                class="small"
                onclick={() => params && (params.crt.params = {})}
                disabled={Object.keys(params.crt.params).length === 0}
                data-tip={t("crt.reset", "すべてプリセットの値に戻す")}>{t("crt.reset", "既定に戻す")}</button
              >
            </div>
            {#each crtVisible as p (p.id)}
              {#if p.min === p.max}
                <p class="crt-head">{p.description}</p>
              {:else}
                <label class="row" class:off={!params.crt.enabled} class:hit={crtHits.params.has(p.id)} data-tip={`${p.id}\n${t("defaults.dblclick", "(ダブルクリックで既定値)")}`}>
                  <span class="name" class:changed={p.id in params.crt.params}>{@render label(p.description, crtHits.params.get(p.id))}</span>
                  <input
                    type="range"
                    use:numeric
                    disabled={!params.crt.enabled}
                    min={p.min}
                    max={p.max}
                    step={p.step}
                    value={crtValue(p)}
                    oninput={(e) => setCrtValue(p, Number((e.target as HTMLInputElement).value))}
                    ondblclick={() => setCrtValue(p, null)}
                  />
                  <span class="val">{fmt(crtValue(p), p.step)}</span>
                </label>
              {/if}
            {/each}
          </details>
        {/if}
      </details>
      {/if}
    {/if}
    {/if}
  </aside>
</main>

{#if osdOpen && params}
  <OsdEditor
    bind:this={osdEditor}
    bind:osd={params.osd}
    standard={params.standard}
    aspect={screenAspect}
    {...osdShape}
    warning={osdWarning}
    onclose={() => (osdOpen = false)}
  />
{/if}

{#if signalPath}
  {#key signalPath}
    <SignalWizard path={signalPath} tape={signalTape} onpick={(p) => (signalPath = p)} onclose={() => (signalPath = null)} />
  {/key}
{/if}

<style>
  .open-osd {
    margin: 4px 0;
  }
  :global(:root) {
    --bg: #15161a;
    --panel: #1d1f25;
    --line: #2c2f38;
    --text: #d9dbe1;
    --muted: #8a8f9c;
    --accent: #5aa9ff;
    --danger: #ff5a5a;
    color-scheme: dark;
  }
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: var(--bg);
    color: var(--text);
    font-family: "Segoe UI", "Yu Gothic UI", "Hiragino Sans", sans-serif;
    font-size: 13px;
  }
  main {
    display: grid;
    grid-template-columns: 1fr 360px;
    /* 行を画面の高さに固定する (auto だと中身に合わせて伸び、パネルのスクロールが効かない) */
    grid-template-rows: minmax(0, 1fr);
    height: 100vh;
    overflow: hidden;
  }
  /* かんたんモードはパッチベイとつまみを並べるので広く取る */
  main.simple {
    grid-template-columns: minmax(0, 1fr) minmax(420px, 480px);
  }
  @media (max-width: 1000px) {
    main.simple {
      grid-template-columns: minmax(0, 1fr) 400px;
    }
  }
  /* 狭い画面 (スマートフォンなど) では縦に並べ、ページ全体をスクロールする */
  @media (max-width: 760px) {
    main:not(.immersive),
    main.simple:not(.immersive) {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto auto;
      height: auto;
      overflow: visible;
    }
    main:not(.immersive) .screen {
      flex: none;
      height: min(75vw, 70vh);
    }
    main:not(.immersive) .panel {
      border-left: none;
      border-top: 1px solid var(--line);
    }
  }
  .loading {
    position: absolute;
    color: var(--muted);
  }
  .mode-switch {
    display: inline-flex;
    flex: none;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow: hidden;
  }
  .mode-switch button {
    border: none;
    border-radius: 0;
    padding: 4px 12px;
    background: var(--panel);
    color: var(--text);
  }
  .mode-switch button.on {
    background: var(--accent);
    color: #0b0d12;
    font-weight: 600;
  }
  .stage {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .toolbar,
  .status {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 8px;
    border-bottom: 1px solid var(--line);
  }
  .status {
    border-top: 1px solid var(--line);
    border-bottom: none;
    color: var(--muted);
    gap: 14px;
    font-variant-numeric: tabular-nums;
  }
  .perf-display {
    flex: 1 1 500px;
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    align-items: center;
    gap: 12px;
  }
  .perf-summary {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .perf-chart {
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
  }
  .perf-total {
    white-space: nowrap;
  }
  .perf-track {
    position: relative;
    display: flex;
    height: 8px;
    min-width: 0;
    overflow: hidden;
    border-radius: 4px;
    background: #30333c;
    box-shadow: inset 0 0 0 1px #414550;
  }
  .perf-track.over-budget {
    box-shadow: inset 0 0 0 1px var(--danger);
  }
  .perf-segment {
    height: 100%;
    flex-shrink: 0;
  }
  .over-budget-text { color: var(--danger); }
  .spacer {
    flex: 1;
  }
  .screen {
    position: relative;
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    background: #000;
    min-height: 0;
    padding: 8px;
    /* 画面の枠の大きさから canvas の大きさを決める (100cqw / 100cqh) */
    container-type: size;
  }
  .playbar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 10px;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }
  .playbar button.on {
    background: var(--accent);
    color: #0b0d12;
  }
  .playbar .seek {
    flex: 1;
    min-width: 0;
  }
  .playbar .time {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .playbar .volume {
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
    white-space: nowrap;
  }
  .playbar .volume input {
    width: 96px;
  }
  canvas {
    /* 754x480 の非正方画素を 4:3 で表示 (MUSE の 1122x1032 は 16:9。--ar を style で上書き)。
       幅を「枠の幅」と「枠の高さ × 縦横比」の小さい方にし、高さは縦横比から決める
       (高さを 100% に固定すると、横長の 16:9 では幅だけ max-width で削られて横に縮む) */
    --ar: 4 / 3;
    aspect-ratio: var(--ar);
    width: min(100cqw, 100cqh * (var(--ar)));
    height: auto;
    flex: none;
    image-rendering: auto;
  }
  .panel {
    background: var(--panel);
    border-left: 1px solid var(--line);
    min-height: 0;
    overflow-y: auto;
    padding: 8px 10px 24px;
  }
  .presets,
  .seed {
    display: flex;
    gap: 6px;
    margin-bottom: 8px;
    align-items: center;
  }
  .presets {
    position: relative;
  }
  .presets > button {
    flex: none;
  }
  .seed input {
    flex: 1;
    min-width: 0;
  }
  details {
    border-top: 1px solid var(--line);
    padding: 6px 0;
  }
  /* 経路の有効化 (詳細モード、検索の下) */
  .path-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    column-gap: 12px;
  }
  .path-grid .path-head {
    grid-column: 1 / -1;
    margin: 4px 0 2px;
    color: var(--muted);
    font-size: 11.5px;
    font-weight: 600;
  }
  .path-grid .path-head:first-child {
    margin-top: 0;
  }
  .search {
    position: sticky;
    top: -8px;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 6px;
    margin: -8px -10px 8px;
    padding: 8px 10px 6px;
    background: var(--panel);
  }
  .search input {
    flex: 1;
    min-width: 0;
  }
  .search .count {
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
  }
  .search .count.none {
    color: #e07a7a;
  }
  details.nomatch > summary {
    color: #5a5e69;
    font-weight: 400;
  }
  summary .hits {
    margin-left: 6px;
    padding: 0 6px;
    border-radius: 8px;
    background: #2a3b52;
    color: var(--accent);
    font-size: 11px;
    font-weight: 600;
  }
  mark {
    background: none;
    color: var(--accent);
    font-weight: 600;
  }
  .hidden {
    display: none;
  }
  summary {
    cursor: pointer;
    font-weight: 600;
    padding: 4px 0;
  }
  .row {
    display: grid;
    grid-template-columns: 118px 1fr 78px;
    align-items: center;
    gap: 6px;
    padding: 2px 0;
  }
  .row.check {
    grid-template-columns: auto 1fr;
  }
  .btns {
    display: flex;
    gap: 4px;
  }
  .row select,
  .row .wide {
    grid-column: 2 / 4;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 4px 0;
  }
  textarea {
    background: #101115;
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    padding: 6px;
    font: 12px/1.45 "Cascadia Mono", Consolas, "MS Gothic", monospace;
    resize: vertical;
    white-space: pre;
  }
  .note {
    margin: 2px 0 6px;
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.5;
  }
  .name {
    color: var(--muted);
  }
  .val {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  input[type="range"] {
    width: 100%;
  }
  /* フォームコントロールのテーマ。コンポーネントのスタイルはスコープされるので、
     Scopes・Oscilloscope・SyncView・Menu の中のボタンにも効くよう :global にする
     (:where で詳細度を 0 にして、各コンポーネントの個別の指定が勝つようにする) */
  :global(:where(button, select, input[type="number"], input[type="text"], input[type="search"])) {
    background: #2a2d36;
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    padding: 4px 8px;
    font: inherit;
  }
  :global(:where(button:hover:not(:disabled))) {
    border-color: var(--accent);
  }
  :global(:where(button, select, input, textarea):disabled) {
    opacity: 0.5;
    cursor: default;
  }
  :global(:where(input[type="range"], input[type="checkbox"], input[type="radio"])) {
    accent-color: var(--accent);
  }
  /* 今の設定では効かないコントロール */
  .off .name,
  .off > span,
  .off .val {
    color: #5a5e69;
  }
  button.rec,
  .rec-label {
    color: var(--danger);
  }
  button.small {
    padding: 1px 6px;
  }
  .err {
    color: var(--danger);
  }
  .toolbar select {
    max-width: 220px;
  }
  .toolbar label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
    white-space: nowrap;
  }
  .toolbar .crop {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px 10px;
  }
  .toolbar .crop label {
    display: flex;
    align-items: center;
    gap: 4px;
    justify-content: space-between;
  }
  .toolbar input.crop-num {
    width: 64px;
    padding: 3px 5px;
  }
  .toolbar input.volume {
    width: 96px;
  }
  .toolbar .item .title {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row input[type="text"] {
    min-width: 0;
  }
  .crt-tools {
    display: flex;
    gap: 6px;
    margin: 4px 0 6px;
  }
  .crt-tools input {
    flex: 1;
    min-width: 0;
    background: #2a2d36;
    color: var(--text);
    border: 1px solid #3a3e4a;
    border-radius: 4px;
    padding: 3px 8px;
    font: inherit;
  }
  .crt-head {
    margin: 8px 0 2px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
  }
  .name.changed {
    color: var(--accent);
  }
  .panels {
    border-top: 1px solid var(--line);
    background: #0c0d10;
  }
  .panels :global(.scopes),
  .panels :global(.osc),
  .panels :global(.ascope),
  .panels :global(.perf-hist) {
    border-top: none;
  }
  .tabs {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    padding: 4px 8px 0;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    padding: 3px 12px;
    border: 1px solid transparent;
    border-bottom: none;
    border-radius: 4px 4px 0 0;
    background: none;
    color: var(--muted);
    margin-bottom: -1px;
  }
  .tabs button:hover {
    color: var(--text);
  }
  .tabs button.on {
    color: var(--text);
    background: #0c0d10;
    border-color: var(--line);
    border-bottom: 1px solid #0c0d10;
    font-weight: 600;
  }
  .tabs .tab-close {
    margin-left: auto;
  }
  /* イマーシブモード: 映像だけを全画面に出す */
  main.immersive {
    grid-template-columns: 1fr;
    background: #000;
  }
  main.immersive .toolbar,
  main.immersive .status,
  main.immersive .playbar,
  main.immersive .panel,
  main.immersive .panels {
    display: none;
  }
  main.immersive .screen {
    padding: 0;
  }
  .drop-overlay {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(0, 0, 0, 0.6);
    border: 3px dashed var(--accent);
    color: #fff;
    font-size: 1.4em;
    pointer-events: none;
  }
  .export-overlay {
    position: absolute;
    inset: 0;
    z-index: 10;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    background: rgba(0, 0, 0, 0.8);
    color: #fff;
  }
  .export-overlay progress {
    width: min(60%, 480px);
    height: 14px;
  }
  .export-title {
    font-size: 1.1em;
  }
  .export-detail {
    font-variant-numeric: tabular-nums;
    opacity: 0.8;
  }
</style>
