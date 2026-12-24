// 起動したときに出す操作ガイド。閉じたあとは H で開き直せる。
import { type Engine, type Quality, type Settings, type Smoothing, SCALE, chooseEngine, chooseQuality, chooseSettings, custom, engine, quality, settings, webgpu } from "./quality.ts";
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
/** 言語や画質を変えて開き直したあとも、ガイドを出しておくための印 */
const REOPEN = "revhs-guide-reopen";

type Row = [string, string];

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, text = "", ...inside: (Node | string)[]) => {
  const e = document.createElement(tag);
  if (text) e.textContent = text;
  e.append(...inside);
  return e;
};

export class Guide {
  private box = document.getElementById("guide") as HTMLDialogElement;

  /** `windowed` は、自前のウィンドウで動いているか (F11 を受けられるか)。`reset` は、すべてをはじめの状態に戻す */
  constructor(windowed: boolean, reset: () => void) {
    const table = (rows: Row[], key: "kbd" | "span") => el("dl", "", ...rows.flatMap(([k, v]) => [el("dt", "", el(key, k)), el("dd", v)]));

    const title = el("h1", "reVHS");
    title.id = "guide-title";
    this.box.setAttribute("aria-labelledby", title.id);
    // 選ぶとページを開き直すので、ガイドを出し直す印を付けておく
    const choices = <T extends string>(id: string, name: string, now: T | null, options: [T, string][], choose: (to: T) => void) => {
      const set = el("fieldset", "", el("legend", name));
      set.id = `guide-${id}`;
      for (const [to, text] of options) {
        const pick = el("input");
        pick.type = "radio";
        pick.name = id;
        pick.value = to;
        pick.checked = to === now;
        pick.addEventListener("change", () => {
          sessionStorage.setItem(REOPEN, "1");
          choose(to);
        });
        set.append(el("label", "", pick, text));
      }
      return set;
    };
    const languages = choices<Language>("language", say("言語", "Language"), language, [["ja", "日本語"], ["en", "English"]], choose);
    languages.querySelectorAll("label").forEach((l) => (l.lang = l.querySelector("input")!.value));
    const qualities = choices<Quality>(
      "quality", say("画質", "Quality"), custom ? null : quality, [["low", say("低", "Low")], ["standard", say("標準", "Standard")], ["high", say("高", "High")]], chooseQuality,
    );
    const engines = choices<Engine>("engine", say("描画", "Graphics API"), engine, [["webgpu", "WebGPU"], ["webgl", "WebGL 2"]], chooseEngine);
    engines.querySelector<HTMLInputElement>("input[value=webgpu]")!.disabled = !webgpu;
    const about = el(
      "p",
      (custom ? say("「詳しい設定」で変えた項目がある。", "Some items were changed under “Advanced settings”.") : {
        low: say("影とにじみを省き、粗く描く。ビデオの信号も簡単な計算で済ませる。", "No shadows or bloom, drawn at a lower resolution, with a simpler video signal model."),
        standard: say("影とにじみを付ける。画素の細かい画面では、少し粗く描く。", "Shadows and bloom, drawn slightly coarser on high-density displays."),
        high: engine === "webgpu"
          ? say("光の照り返しとモーションブラーを加え、影を細かくする。GPU の負荷が高い。", "Adds bounced light, motion blur and finer shadows. Heavy on the GPU.")
          : say("モーションブラーを加え、影を細かくする。光の照り返しは WebGPU のときだけ。", "Adds motion blur and finer shadows. Bounced light needs WebGPU."),
      }[quality]) + (webgpu ? "" : say("この環境では WebGPU を使えない。", " WebGPU is not available here.")),
    );
    const picture = el("section", "", qualities, engines, about, this.advanced());
    picture.id = "guide-picture";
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
          "巻き位置、再生回数、傷み、書き直したラベルと録画の年、デッキとテレビの設定、画質、表示の言語を、はじめの状態に戻します。元には戻せません。デッキの中のテープは棚に戻ります。動画ファイルは消えません。",
          "This resets tape positions, play counts, damage, rewritten labels and years, the deck and TV settings, the graphics quality, and the language. It cannot be undone. A tape in the deck goes back to the shelf. Your video files are not deleted.",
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
        picture,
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

  /** 画質の項目を 1 つずつ変える。まとめて選んでから、ページを開き直して効かせる */
  private advanced(): HTMLElement {
    const next: Settings = { ...settings };
    const apply = el("button", say("適用", "Apply"));
    apply.type = "button";
    apply.addEventListener("click", () => {
      sessionStorage.setItem(REOPEN, "1");
      chooseSettings(next);
    });
    const touched = () => (apply.disabled = (Object.keys(next) as (keyof Settings)[]).every((k) => next[k] === settings[k]));
    const check = (key: "adapt" | "bloom" | "bounce" | "blur" | "light", name: string) => {
      const box = el("input");
      box.type = "checkbox";
      box.checked = next[key];
      box.addEventListener("change", () => {
        next[key] = box.checked;
        touched();
      });
      return el("label", "", box, name);
    };
    const select = <T extends string>(name: string, now: T, options: [T, string][], pick: (to: T) => void) => {
      const list = el("select");
      for (const [value, text] of options) list.add(new Option(text, value, false, value === now));
      list.addEventListener("change", () => {
        pick(list.value as T);
        touched();
      });
      return el("label", "", el("span", name), list);
    };

    const scale = el("input"), percent = el("output");
    scale.type = "range";
    scale.min = `${SCALE.least * 100}`;
    scale.max = `${SCALE.most * 100}`;
    scale.value = `${Math.round(next.scale * 100)}`;
    const show = () => (percent.textContent = `${scale.value}%`);
    show();
    scale.addEventListener("input", () => {
      next.scale = +scale.value / 100;
      show();
      touched();
    });

    const smoothing = select<Smoothing>(
      say("輪郭のならし方", "Anti-aliasing"), next.smoothing,
      [["none", say("なし", "None")], ["fxaa", "FXAA"], ["msaa", "MSAA 4x"], ["traa", "TRAA"]], (to) => (next.smoothing = to),
    );
    const bounce = check("bounce", say("光の照り返し (SSGI)", "Bounced light (SSGI)"));
    bounce.querySelector("input")!.disabled = engine !== "webgpu";
    // 照り返しは TRAA と組で使う
    const tie = () => {
      const list = smoothing.querySelector("select")!;
      list.disabled = engine === "webgpu" && next.bounce;
      if (list.disabled) list.value = next.smoothing = "traa";
      touched();
    };
    bounce.addEventListener("change", tie);
    tie();

    const items = el(
      "div",
      "",
      el("label", "", el("span", say("レンダースケール", "Render scale")), scale, percent),
      check("adapt", say("遅いときは自動で下げる", "Lower it when slow")),
      select(
        say("影", "Shadows"), `${next.shadow}`,
        [["0", say("なし", "None")], ["512", say("粗い", "Coarse")], ["1024", say("標準", "Standard")], ["2048", say("細かい", "Fine")]], (to) => (next.shadow = +to),
      ),
      check("bloom", say("光のにじみ", "Bloom")),
      smoothing,
      check("blur", say("モーションブラー", "Motion blur")),
      check("light", say("ビデオの信号を簡単な計算で済ませる", "Simpler video signal model")),
      bounce,
    );
    const box = el("details", "", el("summary", say("詳しい設定", "Advanced settings")), items, apply);
    box.open = custom;
    return box;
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
