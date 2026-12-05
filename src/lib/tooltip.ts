// ツールチップの文章に装飾を付ける。
// 説明文 (params.ts と英語の対訳) にはマークアップを書かず、ここの規則で色や太字を決める。
// 検索が説明文をそのまま使うのと、{@html} を使わずに済むため。

export type TokenKind = "text" | "strong" | "value" | "key" | "code";
export type Token = { kind: TokenKind; text: string };
export type Sentence = { warn: boolean; tokens: Token[] };
export type Line = { hint: boolean; sentences: Sentence[] };

/** この語を含む文は注意書きとして色を変える */
const WARN =
  /非標準|規格外|未実装|保証されない|優先|効かない|仮定|non-standard|not implemented|not guaranteed|precedence|no effect|assum(?:ed|ption)/i;

/** 括弧で囲んだ行と、操作の説明だけの行は補足 */
const HINT = /^(?:[(（].*[)）]|ダブルクリック.*|[Dd]ouble-click.*)$/;

/** 行頭の「項目名: 」 */
const TERM = /^[^:：。(（<]{1,24}[:：] /;

/** 文頭の「どうすると」 */
const LEAD =
  /^(?:切ると|切れば|オフなら|オフは|オンなら|入れると|上げると|下げると|0 で|0 は|(?:Off|On|Higher|Lower|Wider|Longer|Shorter|Narrower|Larger|Smaller|More|Fewer|Raising|Lowering)\b|0 (?:disables|means)\b)/;

const UNIT =
  "(?:(?:Mbps|kbps|bps|MHz|kHz|Hz|IRE|dB|LSB|µm|µs|ns|ms|px|fps|bits?|bytes?|frames/s)(?![A-Za-z])|%|°|ビット|画素|バイト|フレーム/s|フレーム|フィールド|ライン|秒|倍)";
const NUM = "[+\\-−±]?\\d+(?:\\.\\d+)?";

const INLINE = new RegExp(
  [
    // キー・マウス操作
    "(?<key>(?<![A-Za-z])(?:Ctrl\\+[A-Z]|Ctrl|Shift|Alt|Space|Enter|Esc|F11)(?![A-Za-z])|ダブルクリック|[Dd]ouble-click)",
    // タグ
    "(?<code><[a-z_]+(?:=[^<>]*)?>|</[a-z_]+>)",
    // 大小の向き
    "(?<strong>(?:大きい|小さい|高い|低い|長い|短い|広い|狭い|多い|少ない)ほど)",
    // 数値と単位、画素数
    `(?<value>(?<![A-Za-z0-9_.])(?:\\d{3,4}×\\d{3,4}(?:/\\d{3,4})?|${NUM}(?:\\s?[〜–~]\\s?${NUM})?[ -]?${UNIT}))`,
  ].join("|"),
  "g",
);

function inline(text: string): Token[] {
  const tokens: Token[] = [];
  let at = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > at) tokens.push({ kind: "text", text: text.slice(at, m.index) });
    const kind = Object.entries(m.groups!).find(([, v]) => v !== undefined)![0] as TokenKind;
    tokens.push({ kind, text: m[0] });
    at = m.index + m[0].length;
  }
  if (at < text.length) tokens.push({ kind: "text", text: text.slice(at) });
  return tokens;
}

function sentence(text: string): Sentence {
  const lead = LEAD.exec(text.trimStart())?.[0];
  if (!lead) return { warn: WARN.test(text), tokens: inline(text) };
  const start = text.indexOf(lead);
  const tokens: Token[] = [
    ...inline(text.slice(0, start)),
    { kind: "strong", text: lead },
    ...inline(text.slice(start + lead.length)),
  ];
  return { warn: WARN.test(text), tokens };
}

/** plain: ファイル名やウィンドウ名など、利用者のデータは装飾しない */
export function annotate(text: string, plain = false): Line[] {
  return text
    .split("\n")
    .filter((line) => line.trim() !== "")
    .map((line) => {
      if (plain) return { hint: false, sentences: [{ warn: false, tokens: [{ kind: "text", text: line }] }] };
      const hint = HINT.test(line);
      const term = TERM.exec(line)?.[0] ?? "";
      // 「。」の後と、英語の文末 (次が大文字) で区切る
      const sentences = line
        .slice(term.length)
        .split(/(?<=。)|(?<=[.!?] )(?=[A-Z“0-9])/)
        .filter(Boolean)
        .map(sentence);
      if (term) sentences.unshift({ warn: false, tokens: [{ kind: "strong", text: term }] });
      return { hint, sentences };
    });
}
