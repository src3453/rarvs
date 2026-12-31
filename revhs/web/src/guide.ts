// 起動したときに出す操作ガイド。閉じたあとは H で開き直せる。
import { type Engine, type Quality, type Settings, type Smoothing, SCALE, EFFECT_SCALES, PEAKS, chooseEngine, chooseQuality, chooseSettings, custom, engine, hdrDisplay, quality, settings, webgpu } from "./quality.ts";
import type { Tone } from "./tone.ts";
import type { RoomAudio } from "./audio.ts";
import { BRIGHTNESS_RANGE, brightness } from "./composer.ts";
import { highlight } from "./edge.ts";
import { type Language, choose, language, osd, say } from "./words.ts";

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

  /** 画質などを選んで開き直したところか */
  readonly reopened = sessionStorage.getItem(REOPEN) !== null;

  /** `windowed` は、自前のウィンドウで動いているか (F11 を受けられるか)。`reset` は、すべてをはじめの状態に戻す。`stream` は、配信モードにする */
  constructor(windowed: boolean, audio: RoomAudio, reset: () => void, stream: () => void, script: (kanji: boolean) => void) {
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
        high: say(
          "映り込み、隅の陰り、被写界深度、モーションブラーを加え、影を細かくする。GPU の負荷が高い。",
          "Adds reflections, ambient occlusion, depth of field, motion blur and finer shadows. Heavy on the GPU.",
        ),
      }[quality]) + (webgpu ? "" : say("この環境では WebGPU を使えない。", " WebGPU is not available here.")),
    );
    const picture = el("section", "", qualities, engines, about, this.advanced());
    picture.id = "guide-picture";
    // 明るさとハイライトと音の設定は、開き直さずにすぐ効く
    const level = el("input"), percent = el("output"), usual = el("button", say("標準に戻す", "Reset"));
    level.type = "range";
    [level.min, level.max, level.step] = [BRIGHTNESS_RANGE.least, BRIGHTNESS_RANGE.most, BRIGHTNESS_RANGE.step].map(String);
    level.setAttribute("aria-label", say("画面の明るさ", "Screen brightness"));
    usual.type = "button";
    usual.className = "plain";
    const show = () => {
      level.value = `${brightness.percent}`;
      percent.textContent = `${brightness.percent}%`;
      usual.disabled = brightness.percent === 100;
    };
    level.addEventListener("input", () => {
      brightness.percent = +level.value;
      show();
    });
    usual.addEventListener("click", () => {
      brightness.percent = 100;
      show();
    });
    show();
    const light = el(
      "section",
      "",
      el("fieldset", "", el("legend", say("画面の明るさ", "Screen brightness")), level, percent, usual),
      el("p", say("部屋も含めた全体の明るさ。テレビだけを変えるときは、テレビの BRIGHT を押す。", "Brightness of the whole view, room included. To change only the TV, press BRIGHT on the TV.")),
    );
    light.id = "guide-brightness";
    const lit = el("input");
    lit.type = "checkbox";
    lit.checked = highlight.on;
    lit.addEventListener("change", () => (highlight.on = lit.checked));
    const pointing = el(
      "section",
      "",
      el("fieldset", "", el("legend", say("ハイライト", "Highlight")), el("label", "", lit, say("指したものを光らせる", "Light up what you point at"))),
      el("p", say("マウスを当てると、押したときに動く部品がゆっくり明滅する。", "The part that a click would operate glows slowly under the mouse.")),
    );
    pointing.id = "guide-highlight";
    const whine = el("input");
    whine.type = "checkbox";
    whine.checked = audio.whining;
    whine.addEventListener("change", () => (audio.whining = whine.checked));
    const sound = el(
      "section",
      "",
      el("fieldset", "", el("legend", say("音", "Sound")), el("label", "", whine, say("ブラウン管の高周波音", "CRT whine"))),
      el("p", say("ブラウン管テレビがついているあいだ、約 15.7 kHz の「キーン」という音が小さく鳴る。人によっては聞こえない。", "A faint, high-pitched tone (about 15.7 kHz) while the CRT TV is on. Not everyone can hear it.")),
    );
    sound.id = "guide-sound";
    const pick = (kanji: boolean, name: string) => {
      const o = el("input");
      o.type = "radio";
      o.name = "osd";
      o.checked = osd.kanji === kanji;
      o.addEventListener("change", () => {
        osd.kanji = kanji;
        script(kanji);
      });
      return el("label", "", o, name);
    };
    // 英語の画面表示には、選べる字がない
    const captions = el(
      "section",
      "",
      el("fieldset", "", el("legend", "画面表示の字"), pick(false, "カタカナ"), pick(true, "漢字")),
      el("p", "デッキとテレビが画面に出す文字を、カタカナで書くか、漢字で書くか。"),
    );
    captions.id = "guide-osd";
    const steps = el(
      "ol",
      "",
      ...[
        say("左の灯りのひもを引く", "Pull the lamp cord on the left"),
        say("棚のテープをクリックして抜き取る。箱はフォルダで、クリックすると中が見える", "Click a tape on the shelf to take it. The boxes are folders; click one to look inside"),
        say("テープを持ったまま、デッキをクリックして入れる", "With the tape in hand, click the deck to insert it"),
        ...(windowed ? [say("動画ファイルをウィンドウに落とすと、すぐにデッキに入る", "Or drop a video file on the window; it goes straight into the deck")] : []),
        say("右の段ボール箱のラベルに YouTube の URL を書くと、テープが届く", "Write a YouTube URL on the cardboard box at the right to order a tape"),
        say("テレビの POWER とデッキの PLAY を押す", "Press POWER on the TV and PLAY on the deck"),
        say("壁のチラシのテレビをクリックすると、それに入れ替わる。ブラウン管、液晶、ワイド液晶の 3 台", "Click a TV on the wall flyer to swap to it: CRT, LCD, or wide LCD"),
        say("カメラやほかのアプリの映像は、壁の箱で選ぶ。デッキの電源を入れて、VIDEO SWITCH を LINE IN にすると、テレビに映る", "For a camera or another app, pick it on the wall box, turn the deck on, and set its VIDEO SWITCH to LINE IN"),
        say("その映像を録るには、棚の録画用テープをデッキに入れて、REC を押す", "To record it, put a blank tape from the shelf in the deck and press REC"),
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
      ["O", say("録画", "Record")],
      ["I", say("ビデオスイッチ (デッキ / ライン入力)", "Video switch (deck / line in)")],
      ["↑ ↓", say("音量", "Volume")],
      ["Enter", say("デッキの設定メニューを開く・決定", "Open the deck menu, select")],
      [say("メニュー中 ↑ ↓ ← →", "In menu ↑ ↓ ← →"), say("選ぶ・値を変える", "Move, adjust")],
      [say("メニュー中 Backspace", "In menu Backspace"), say("戻る・閉じる", "Back, close")],
      ["P", say("テレビの電源", "TV power")],
      ["V", say("入力切替", "TV input")],
      ["M", say("テレビのメニュー", "TV menu")],
      ["N", say("テレビの取り替え (ブラウン管 / 液晶 / ワイド液晶)", "Swap the TV (CRT / LCD / wide LCD)")],
      ["C", say("映像の線の差し替え", "Swap the video cable")],
      ["X", say("壁の箱の線をさす / 抜く", "Plug / unplug the wall box")],
      ["R", say("リモコン", "Remote control")],
      ["L", say("灯り", "Lamp")],
      ["T", say("時計を 1 時間進める", "Clock 1 hour ahead")],
      ["0 - 9", say("見る場所を変える", "Change the view")],
      ["B", say("配信モードにする / 部屋に戻る", "Streaming mode / back to the room")],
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
          "巻き位置、再生回数、傷み、書き直したラベルと録画の年、デッキとテレビの設定、画質、画面の明るさ、音、画面表示の字、表示の言語を、はじめの状態に戻します。元には戻せません。デッキの中のテープは棚に戻ります。動画ファイルと録画は消えません。",
          "This resets tape positions, play counts, damage, rewritten labels and years, the deck and TV settings, the graphics quality, the screen brightness, the sound option, and the language. It cannot be undone. A tape in the deck goes back to the shelf. Your video files and recordings are not deleted.",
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
    const live = el("button", say("配信モードにする", "Start streaming mode"));
    live.type = "button";
    live.className = "plain";
    live.addEventListener("click", () => {
      this.box.close();
      stream();
    });
    const casting = el(
      "section",
      "",
      el("h2", say("配信モード", "Streaming mode")),
      el("p", say("テレビの画面だけを映す。画面をクリックすると、動画、カメラ、エフェクトなどを選べる。", "Shows only the TV screen. Click it to choose a video or camera and set the effects.")),
      live,
    );
    casting.id = "guide-stream";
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
        light,
        pointing,
        sound,
        ...(language === "ja" ? [captions] : []),
        el("h2", say("操作ガイド", "How to play a tape")),
        steps,
        casting,
        el("section", "", el("h2", say("マウス", "Mouse")), table(mouse, "span")),
        el("section", "", el("h2", say("キー", "Keys")), table(keys, "kbd")),
        el(
          "section",
          "",
          el("h2", say("音楽", "Music")),
          el("p", MUSIC.map(([title, artist]) => `“${title}” ${artist}`).join(say("、", ", "))),
          el("p", say("出典: Free Music Archive。ライセンス: CC BY 4.0 (creativecommons.org/licenses/by/4.0)。音量と形式を変更。", "Source: Free Music Archive. License: CC BY 4.0 (creativecommons.org/licenses/by/4.0). Volume and format changed.")),
          el("p", say("デッキの蓋の音: UltraRaid_", "Deck lid sounds: UltraRaid_")),
          el("p", say("ボタンの音: Phil Strahl (PixelProphecy) “Mechanical Buttons (DaVinci Resolve Advanced Panel)” (freesound.org/s/497026、CC BY 4.0、切り出しと音量の変更)。", "Button sounds: “Mechanical Buttons (DaVinci Resolve Advanced Panel)” by Phil Strahl (PixelProphecy) (freesound.org/s/497026, CC BY 4.0; trimmed, level changed).")),
          el("p", say("照明のひもの音: Phil Strahl (PixelProphecy) “Light Switch on Lamp” (freesound.org/s/497020、CC BY 4.0、切り出し・並べ替え・音量の変更)。", "Light cord sound: “Light Switch on Lamp” by Phil Strahl (PixelProphecy) (freesound.org/s/497020, CC BY 4.0; trimmed, rearranged, level changed).")),
          el("p", say("テレビのスピーカーの響き: AdventureKid “AK-SPKRS” (CC BY 4.0、形式・長さ・音量を変更)。部屋の響き: Conner’s Impulse Response Library (MIT)。", "Television speaker response: “AK-SPKRS” by AdventureKid (CC BY 4.0; format, length and level changed). Room response: Conner’s Impulse Response Library (MIT).")),
        ),
        wipe,
        el("footer", "", el("label", "", again, say("起動時に表示する", "Show at startup")), close),
      ),
    );
    // 紙の外を押しても閉じる
    this.box.addEventListener("click", (e) => e.target === this.box && this.box.close());
    sessionStorage.removeItem(REOPEN);
    if (this.wanted || this.reopened) this.show();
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
    const check = (key: "adapt" | "bloom" | "ssr" | "ssao" | "blur" | "dof" | "light" | "hdr", name: string) => {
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

    const portion = (key: "ssrScale" | "ssaoScale", name: string) =>
      select(name, `${next[key]}`, EFFECT_SCALES.map((s) => [`${s}`, `${s * 100}%`]), (to) => (next[key] = +to));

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
      say("アンチエイリアス", "Anti-aliasing"), next.smoothing,
      [["none", say("なし", "None")], ["fxaa", "FXAA"], ["msaa", "MSAA 4x"]], (to) => (next.smoothing = to),
    );
    const tone = select<Tone>(
      say("トーンマッピング", "Tone mapping"), next.tone,
      [["neutral", "Neutral"], ["aces", "ACES"], ["agx", "AgX"], ["gt7", "GT7"], ["reinhard", "Reinhard"], ["none", say("なし", "None")]], (to) => (next.tone = to),
    );
    const hdr = check("hdr", say("HDR で出力", "HDR output"));
    const why = engine === "webgl" ? say("WebGPU だけ", "WebGPU only") : hdrDisplay.matches ? "" : say("今の画面は SDR", "this display is SDR");
    if (why) hdr.append(` (${why})`);
    hdr.querySelector("input")!.disabled = engine === "webgl" && !next.hdr;
    touched();

    const items = el(
      "div",
      "",
      el("label", "", el("span", say("レンダースケール", "Render scale")), scale, percent),
      check("adapt", say("遅いときは自動で下げる", "Lower it when slow")),
      select(
        say("影", "Shadows"), `${next.shadow}`,
        [["0", say("なし", "None")], ["512", say("粗い", "Coarse")], ["1024", say("標準", "Standard")], ["2048", say("細かい", "Fine")]], (to) => (next.shadow = +to),
      ),
      check("bloom", say("ブルーム", "Bloom")),
      tone,
      hdr,
      select(say("HDR の最大の明るさ", "HDR peak brightness"), `${next.peak}`, PEAKS.map((p) => [`${p}`, say(`SDR の白の ${p} 倍`, `${p}× SDR white`)]), (to) => (next.peak = +to)),
      smoothing,
      check("blur", say("モーションブラー", "Motion blur")),
      check("dof", say("被写界深度", "Depth of field")),
      check("light", say("ビデオ信号の簡易モデル", "Simpler video signal model")),
      check("ssr", say("映り込み (SSR)", "Reflections (SSR)")),
      portion("ssrScale", say("SSR の解像度", "SSR resolution")),
      check("ssao", say("隅の陰り (SSAO)", "Ambient occlusion (SSAO)")),
      portion("ssaoScale", say("SSAO の解像度", "SSAO resolution")),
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

  close(): void {
    this.box.close();
  }

  show(): void {
    if (this.box.open) return;
    this.box.showModal();
    // 閉じるボタンに合わせて下まで送られるので、頭から見せる
    this.box.scrollTop = 0;
  }
}
