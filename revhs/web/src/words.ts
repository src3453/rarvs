// 画面に出る短い言葉。ブラウザの言語が日本語でなければ英語にする
const ja = (navigator.language || "ja").toLowerCase().startsWith("ja");

export const say = (japanese: string, english: string): string => (ja ? japanese : english);

export function length(seconds: number): string {
  const m = Math.max(1, Math.round(seconds / 60));
  return m < 60 ? say(`${m}分`, `${m} min`) : say(`${Math.floor(m / 60)}時間${m % 60}分`, `${Math.floor(m / 60)} h ${m % 60} min`);
}
