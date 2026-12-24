// 画面に出る短い言葉と、その言語。選んでいなければ OS の言語に合わせ、日本語でなければ英語にする
export type Language = "ja" | "en";

const CHOSEN = "revhs-language";
/** OS の言語 (ウィンドウで動いているときは、WebView が OS の表示言語を返す) */
const system: Language = (navigator.language || "ja").toLowerCase().startsWith("ja") ? "ja" : "en";
const chosen = localStorage.getItem(CHOSEN);

export const language: Language = chosen === "ja" || chosen === "en" ? chosen : system;
document.documentElement.lang = language;

/** 言語を選んで、ページを開き直す (描いてある字をすべて作り直すため)。OS と同じなら、選んだことを忘れて OS に従う */
export function choose(to: Language): void {
  if (to === system) localStorage.removeItem(CHOSEN);
  else localStorage.setItem(CHOSEN, to);
  location.reload();
}

export const say = <T>(japanese: T, english: T): T => (language === "ja" ? japanese : english);

/** 日本語の部屋で、デッキとテレビの画面の文字も日本語にするか。戻すときは `host/src/words.rs` の同じ名前の値も変える */
const JAPANESE_OSD = false;
/** デッキとテレビの画面に出す言葉を選ぶ */
export const osd = (japanese: string, english: string): string => (JAPANESE_OSD ? say(japanese, english) : english);

const CJK = /[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]/;
/** 手書きの題を縦書きにするか。英語では、日本語の題も横に書く */
export const vertical = (text: string): boolean => language === "ja" && CJK.test(text);

export function length(seconds: number): string {
  const m = Math.max(1, Math.round(seconds / 60));
  return m < 60 ? say(`${m}分`, `${m} min`) : say(`${Math.floor(m / 60)}時間${m % 60}分`, `${Math.floor(m / 60)} h ${m % 60} min`);
}
