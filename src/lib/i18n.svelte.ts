// 表示言語の切り替え。
// - 初回は OS の言語 (WebView2 の navigator.language) に合わせる
// - 選んだ設定は localStorage に残す ("auto" なら毎回 OS に合わせる)
// - 日本語の原文は呼び出し側に置き、英語の対訳だけを en.ts に持つ (gettext 風)
import { en } from "./i18n/en.ts";
import { engine } from "./i18n/en-engine.ts";

export type Locale = "ja" | "en";
/** "auto" = OS の言語に合わせる */
export type LocalePreference = "auto" | Locale;
export type Vars = Record<string, string | number>;

const STORAGE_KEY = "vhs-locale";
const FALLBACK: Locale = "ja";

function osLocale(): Locale {
  if (typeof navigator === "undefined") return FALLBACK;
  const languages = navigator.languages?.length ? navigator.languages : [navigator.language];
  const primary = (languages[0] ?? "").toLowerCase();
  return primary.startsWith("ja") ? "ja" : primary ? "en" : FALLBACK;
}

function readPreference(): LocalePreference {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    if (v === "ja" || v === "en" || v === "auto") return v;
  } catch {}
  return "auto";
}

function applyDocumentLang(locale: Locale) {
  if (typeof document !== "undefined") document.documentElement.lang = locale;
}

let preferenceState = $state<LocalePreference>(readPreference());
let localeState = $state<Locale>(preferenceState === "auto" ? osLocale() : preferenceState);
applyDocumentLang(localeState);

export const i18n = {
  /** 解決済みの表示言語 */
  get locale(): Locale {
    return localeState;
  },
  /** 設定値 ("auto" / "ja" / "en") */
  get preference(): LocalePreference {
    return preferenceState;
  },
  setPreference(preference: LocalePreference) {
    preferenceState = preference;
    localeState = preference === "auto" ? osLocale() : preference;
    try {
      localStorage.setItem(STORAGE_KEY, preference);
    } catch {}
    applyDocumentLang(localeState);
  },
};

if (typeof window !== "undefined") {
  // OS の言語が変わったら "auto" のときだけ追従する
  window.addEventListener("languagechange", () => {
    if (preferenceState === "auto") localeState = osLocale();
  });
}

/** 表示言語 (effect の中から読むと切り替えに追従する) */
export function locale(): Locale {
  return localeState;
}

function fill(text: string, vars?: Vars): string {
  if (!vars) return text;
  return text.replace(/\{(\w+)\}/g, (m, key: string) => (key in vars ? String(vars[key]) : m));
}

/** UI の文言。英語がなければ日本語のまま */
export function t(key: string, ja: string, vars?: Vars): string {
  const text = localeState === "en" ? (en.chrome[key] ?? ja) : ja;
  return fill(text, vars);
}

// ---- パラメータ (params.ts の定義) の対訳 ----
// キーは表示上の名前ではなく、変わらない path と値にする。

export function pLabel(path: string, ja: string): string {
  return localeState === "en" ? (en.params.labels[path] ?? ja) : ja;
}

export function pHelp(path: string, ja: string): string {
  return localeState === "en" ? (en.params.help[path] ?? ja) : ja;
}

export function pOption(path: string, value: string, ja: string): string {
  return localeState === "en" ? (en.params.options[path]?.[value] ?? ja) : ja;
}

export function pGroupTitle(ja: string): string {
  return localeState === "en" ? (en.params.groups[ja] ?? ja) : ja;
}

/** グループの説明。キーはグループの見出し */
export function pGroupNote(title: string, ja: string): string {
  return localeState === "en" ? (en.params.notes[title] ?? ja) : ja;
}

export function pPreset(ja: string): string {
  return localeState === "en" ? (en.params.presets[ja] ?? ja) : ja;
}

export function pPresetNote(ja: string): string {
  return localeState === "en" ? (en.params.presetNotes[ja] ?? ja) : ja;
}

export function pPresetCategory(ja: string): string {
  return localeState === "en" ? (en.params.presetCategories[ja] ?? ja) : ja;
}

export function pUnit(ja: string): string {
  return localeState === "en" ? (en.params.units[ja] ?? ja) : ja;
}

// 原文 → 正規表現。{x} の部分を取り出す
const engineRules = engine.map(([ja, text]) => {
  const names = [...ja.matchAll(/\{(\w+)\}/g)].map((m) => m[1]);
  const parts = ja.split(/\{\w+\}/).map((s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  return { re: new RegExp(`^${parts.join("([\\s\\S]*)")}$`), names, text };
});

/** エンジンが返すエラー (日本語) を表示言語に合わせる。対訳がなければそのまま */
export function engineMessage(raw: string): string {
  if (localeState !== "en") return raw;
  const body = raw.replace(/^Error: /, "");
  for (const { re, names, text } of engineRules) {
    const m = re.exec(body);
    if (m) return fill(text, Object.fromEntries(names.map((n, i) => [n, engineMessage(m[i + 1])])));
  }
  return raw;
}

/** エンジンが返す入力名 (日本語) を表示言語に合わせる */
export function sourceName(raw: string): string {
  if (localeState !== "en" || !raw) return raw;
  if (raw === "テストパターン") return t("pattern.diagnostic", raw);
  if (raw === "SMPTE カラーバー") return t("pattern.smpte", raw);
  if (raw === "EBU カラーバー") return t("pattern.ebu", raw);
  const named = [
    ["画像: ", "source.image"],
    ["カメラ: ", "source.camera"],
    ["ウィンドウ: ", "source.window"],
    ["動画: ", "source.file"],
    ["信号: ", "source.signal"],
  ] as const;
  for (const [prefix, key] of named) {
    if (raw.startsWith(prefix)) return t(key, raw, { name: raw.slice(prefix.length) });
  }
  return raw;
}
