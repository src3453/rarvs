// 起動したときに出す操作ガイド。閉じたあとは H で開き直せる。
import { type Language, choose, language, say } from "./words.ts";

/** CC BY 4.0 の表示。`revhs/host/assets/music/SOURCES.md` と合わせる */
const MUSIC: [string, string][] = [
  ["Haircomb Disco", "Colorcast"],
  ["ISO 9660", "Colorcast"],
  ["Tomorrow", "Colorcast"],
  ["Airways", "Joseph Sacco"],
  ["Pondering", "Joseph Sacco"],
  ["05", "amholt"],
];

const HIDE = "revhs-guide-hidden";
/** 言語を変えて開き直したあとも、ガイドを出しておくための印 */
const REOPEN = "revhs-guide-reopen";

type Row = [string, string];

export class Guide {
  private box = document.getElementById("guide") as HTMLDialogElement;

  /** `windowed` は、自前のウィンドウで動いているか (F11 を受けられるか)。`reset` は、すべてをはじめの状態に戻す */
  constructor(windowed: boolean, reset: () => void) {
    const el = <K extends keyof HTMLElementTagNameMap>(tag: K, text = "", ...inside: (Node | string)[]) => {
      const e = document.createElement(tag);
      if (text) e.textContent = text;
      e.append(...inside);
      return e;
    };
    const table = (rows: Row[], key: "kbd" | "span") => el("dl", "", ...rows.flatMap(([k, v]) => [el("dt", "", el(key, k)), el("dd", v)]));

    const title = el("h1", "reVHS");
    title.id = "guide-title";
    this.box.setAttribute("aria-labelledby", title.id);
    const languages = el("fieldset", "", el("legend", say("言語", "Language")));
    languages.id = "guide-language";
    for (const [to, name] of [["ja", "日本語"], ["en", "English"]] as [Language, string][]) {
      const pick = el("input");
      pick.type = "radio";
      pick.name = "language";
      pick.checked = to === language;
      pick.addEventListener("change", () => {
        sessionStorage.setItem(REOPEN, "1");
        choose(to);
      });
      const label = el("label", "", pick, name);
      label.lang = to;
      languages.append(label);
    }
    const steps = el(
      "ol",
      "",
      ...[
        say("左の灯りのひもを引く", "Pull the lamp cord on the left"),
        say("棚のテープをクリックして抜き取る。箱はフォルダで、クリックすると中が見える", "Click a tape on the shelf to take it. The boxes are folders; click one to look inside"),
        say("テープを持ったまま、デッキをクリックして入れる", "With the tape in hand, click the deck to insert it"),
        ...(windowed ? [say("動画ファイルをウィンドウに落とすと、すぐにデッキに入る", "Or drop a video file on the window; it goes straight into the deck")] : []),
        say("右の段ボール箱のラベルに YouTube の URL を書くと、テープが届く", "Write a YouTube URL on the cardboard box at the right to order a tape"),
        say("カメラやほかのアプリの映像は、壁の箱で選び、箱の線をテレビの横にさして、V で VIDEO 2 に切り替える", "For a camera or another app, pick it on the wall box, plug the box's cable into the side of the TV, then press V for VIDEO 2"),
        say("テレビの POWER とデッキの PLAY を押す", "Press POWER on the TV and PLAY on the deck"),
      ].map((t) => el("li", t)),
    );
    const mouse: Row[] = [
      [say("クリック", "Click"), say("触る・近づく", "Touch, move closer")],
      [say("右クリック", "Right-click"), say("一歩下がる", "Step back")],
      [say("ドラッグ", "Drag"), say("見回す・テープを裏返す", "Look around, turn a tape")],
      [say("ホイール", "Wheel"), say("寄り引き・棚をめくる", "Zoom, page the shelf")],
    ];
    const keys: Row[] = [
      ["Space", say("再生 / 一時停止", "Play / pause")],
      ["S", say("停止", "Stop")],
      ["← →", say("巻き戻し / 早送り", "Rewind / fast forward")],
      ["E", say("取り出し", "Eject")],
      ["↑ ↓", say("音量", "Volume")],
      ["Enter", say("デッキの設定メニューを開く・決定", "Open the deck menu, select")],
      [say("メニュー中 ↑ ↓ ← →", "In menu ↑ ↓ ← →"), say("選ぶ・値を変える", "Move, adjust")],
      [say("メニュー中 Backspace", "In menu Backspace"), say("戻る・閉じる", "Back, close")],
      ["P", say("テレビの電源", "TV power")],
      ["V", say("入力切替", "TV input")],
      ["M", say("テレビのメニュー", "TV menu")],
      ["C", say("映像の線の差し替え", "Swap the video cable")],
      ["X", say("壁の箱の線をさす / 抜く", "Plug / unplug the wall box")],
      ["R", say("リモコン", "Remote control")],
      ["L", say("灯り", "Lamp")],
      ["T", say("時計を 1 時間進める", "Clock 1 hour ahead")],
      ["0 - 9", say("見る場所を変える", "Change the view")],
      ["D", say("デバッグ表示", "Debug overlay")],
      ...(windowed ? [["F11", say("全画面", "Full screen")] as Row] : []),
      ["H", say("このガイド", "This guide")],
    ];

    const again = el("input");
    again.type = "checkbox";
    again.checked = this.wanted;
    again.addEventListener("change", () => (again.checked ? localStorage.removeItem(HIDE) : localStorage.setItem(HIDE, "1")));
    const close = el("button", say("閉じる", "Close"));
    close.type = "button";
    close.autofocus = true;
    close.addEventListener("click", () => this.box.close());

    // 元に戻せないので、何が消えるかを見せてから、もう一度押してもらう
    const button = (text: string, press: () => void) => {
      const b = el("button", text);
      b.type = "button";
      b.addEventListener("click", press);
      return b;
    };
    const ask = button(say("すべてリセット…", "Reset everything…"), () => sure(true));
    const cancel = button(say("やめる", "Cancel"), () => sure(false));
    const erase = button(say("リセットする", "Reset"), () => {
      erase.disabled = true;
      reset();
    });
    ask.className = cancel.className = "plain";
    const warning = el(
      "div",
      "",
      el(
        "p",
        say(
          "巻き位置、再生回数、傷み、書き直したラベルと録画の年、デッキとテレビの設定、表示の言語を、はじめの状態に戻します。元には戻せません。デッキの中のテープは棚に戻ります。動画ファイルは消えません。",
          "This resets tape positions, play counts, damage, rewritten labels and years, the deck and TV settings, and the language. It cannot be undone. A tape in the deck goes back to the shelf. Your video files are not deleted.",
        ),
      ),
      cancel,
      erase,
    );
    const sure = (open: boolean) => {
      warning.hidden = !open;
      ask.hidden = open;
      erase.disabled = false;
      if (open) {
        warning.scrollIntoView({ block: "nearest" });
        cancel.focus();
      }
    };
    sure(false);
    this.box.addEventListener("close", () => sure(false));
    const wipe = el("section", "", el("h2", say("リセット", "Reset")), ask, warning);
    wipe.id = "guide-reset";

    this.box.append(
      el(
        "div",
        "",
        languages,
        title,
        el("p", say("夜ふかしの部屋に、ブラウン管がひとつ。\n棚からテープを抜いて、この前の続きを見よう。", "A dark room, a glowing tube, a shelf of tapes.\nPick one and carry on from where you stopped.")),
        el("h2", say("操作ガイド", "How to play a tape")),
        steps,
        el("section", "", el("h2", say("マウス", "Mouse")), table(mouse, "span")),
        el("section", "", el("h2", say("キー", "Keys")), table(keys, "kbd")),
        el(
          "section",
          "",
          el("h2", say("音楽", "Music")),
          el("p", MUSIC.map(([title, artist]) => `“${title}” ${artist}`).join(say("、", ", "))),
          el("p", say("出典: Free Music Archive。ライセンス: CC BY 4.0 (creativecommons.org/licenses/by/4.0)。音量と形式を変更。", "Source: Free Music Archive. License: CC BY 4.0 (creativecommons.org/licenses/by/4.0). Volume and format changed.")),
          el("p", say("テレビのスピーカーの響き: AdventureKid “AK-SPKRS” (CC BY 4.0、形式・長さ・音量を変更)。部屋の響き: Conner’s Impulse Response Library (MIT)。", "Television speaker response: “AK-SPKRS” by AdventureKid (CC BY 4.0; format, length and level changed). Room response: Conner’s Impulse Response Library (MIT).")),
        ),
        wipe,
        el("footer", "", el("label", "", again, say("起動時に表示する", "Show at startup")), close),
      ),
    );
    // 紙の外を押しても閉じる
    this.box.addEventListener("click", (e) => e.target === this.box && this.box.close());
    const reopen = sessionStorage.getItem(REOPEN) !== null;
    sessionStorage.removeItem(REOPEN);
    if (this.wanted || reopen) this.show();
  }

  private get wanted(): boolean {
    return localStorage.getItem(HIDE) === null;
  }

  get shown(): boolean {
    return this.box.open;
  }

  show(): void {
    if (this.box.open) return;
    this.box.showModal();
    // 閉じるボタンに合わせて下まで送られるので、頭から見せる
    this.box.scrollTop = 0;
  }
}
