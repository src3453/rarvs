// 配信モードの設定画面。テレビの画面だけを映しているあいだ、画面を押すと出る。
// 設定はデッキ本体が持つので、ここでは届いた値を見せて、変えたぶんを送る。
import {
  type Cable, type Card, type DeckButton, type DeckState, type Link, type Outputs, type ParcelState, type PictureState, type Shelf, type SourceKind, type StreamLook, type StreamState,
  type TapeFormat, type TapeSpeed, type TvKind, type TvState, type WallState, type Fit, type YcMode,
} from "./link.ts";
import { letter } from "./parcel.ts";
import { length, say } from "./words.ts";

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, text = "", ...inside: (Node | string)[]) => {
  const e = document.createElement(tag);
  if (text) e.textContent = text;
  e.append(...inside);
  return e;
};

const button = (text: string, press: () => void) => {
  const b = el("button", text);
  b.type = "button";
  b.addEventListener("click", press);
  return b;
};

/** つまみを動かしているあいだに、本体へ送る間隔 [ミリ秒] */
const SEND_EVERY = 60;
/** 最後に変えてから、本体の値に合わせ直すまで [ミリ秒]。往復のあいだに届く古い値で、つまみが戻らないようにする */
const SETTLE = 400;

/** 本体の値と、変えたばかりでまだ往復していないぶん */
class Draft<T extends object> {
  private host: T | null = null;
  private mine: Partial<T> = {};
  private sending = 0;
  private settling = 0;

  constructor(private send: (all: T) => void, private changed: () => void) {}

  get now(): T | null {
    return this.host && { ...this.host, ...this.mine };
  }

  take(host: T): void {
    this.host = host;
  }

  set(change: Partial<T>): void {
    if (!this.host) return;
    Object.assign(this.mine, change);
    clearTimeout(this.settling);
    this.settling = window.setTimeout(() => {
      this.mine = {};
      this.changed();
    }, SETTLE);
    this.sending ||= window.setTimeout(() => {
      this.sending = 0;
      this.send(this.now!);
    }, SEND_EVERY);
    this.changed();
  }
}

type Screen = Pick<TvState, "volume" | "mute" | "brightness" | "overscan" | "yc" | "fit">;

const clock = (seconds: number): string => {
  const s = Math.max(0, Math.round(seconds)), two = (n: number) => `${n}`.padStart(2, "0");
  return `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
};

const PLAYING = new Set(["play", "cue", "review", "still", "thread"]);

export class StreamPanel {
  private box = document.getElementById("stream") as HTMLElement;
  private stream = new Draft<StreamState>((to) => this.link.send({ t: "stream", to }), () => this.refresh());
  private picture = new Draft<PictureState>((to) => this.link.send({ t: "picture", to }), () => this.refresh());
  private screen = new Draft<Screen>((to) => this.link.send({ t: "screen", to }), () => this.refresh());
  private deck: DeckState | null = null;
  private tv: TvState | null = null;
  private wall: WallState | null = null;
  private outputs: Outputs | null = null;
  private parcel: ParcelState = { state: "empty" };
  private shelf: Shelf | null = null;
  /** 届いた値を部品に映す手順 */
  private syncs: (() => void)[] = [];
  /** ここから取り寄せた動画を待っている */
  private expecting = false;
  private note = el("p");
  private files = el("ul");
  private inputs = el("ul");
  private names = "";

  constructor(private link: Link, windowed: boolean, guide: () => void) {
    this.box.setAttribute("aria-label", say("配信モードの設定", "Streaming mode settings"));
    this.note.className = "note";
    this.note.setAttribute("role", "alert");
    this.note.hidden = true;
    const close = button(say("閉じる", "Close"), () => this.toggle(false));
    this.box.append(
      el("header", "", el("h1", say("配信モード", "Streaming mode")), close),
      this.note,
      this.sources(windowed),
      this.effects(),
      this.pictures(),
      this.set(),
      this.sound(),
      this.sending(),
      el(
        "footer",
        "",
        button(say("画質と操作ガイド", "Graphics and guide"), guide),
        button(say("部屋に戻る", "Back to the room"), () => this.leave()),
      ),
    );
  }

  get shown(): boolean {
    return !this.box.hidden;
  }

  toggle(on = !this.shown): void {
    if (this.shown === on) return;
    this.box.hidden = !on;
    if (on) this.refresh();
    else {
      this.say(null);
      // 閉じたあとも入力を探し続けないようにする
      if (this.wall?.choosing) this.link.wall("cancel");
      if (this.box.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    }
  }

  enter(): void {
    this.change({ on: true });
  }

  leave(): void {
    this.toggle(false);
    this.change({ on: false });
  }

  /** 配信に映らないように、知らせは設定画面の中だけに出す */
  say(text: string | null): void {
    this.note.textContent = text;
    this.note.hidden = !text;
  }

  state(deck: DeckState, tv: TvState, parcel: ParcelState, wall: WallState, stream: StreamState, picture: PictureState, outputs: Outputs): void {
    this.outputs = outputs;
    [this.deck, this.tv, this.parcel, this.wall] = [deck, tv, parcel, wall];
    this.stream.take(stream);
    this.picture.take(picture);
    this.screen.take({ volume: tv.volume, mute: tv.mute, brightness: tv.brightness, overscan: tv.overscan, yc: tv.yc, fit: tv.fit });
    if (this.expecting && parcel.state === "tape") {
      this.expecting = false;
      this.link.send({ t: "show", id: parcel.id });
      this.link.send({ t: "unbox" });
    } else if (parcel.state === "error") this.expecting = false;
    this.refresh();
  }

  show(shelf: Shelf): void {
    this.shelf = shelf;
    this.list();
  }

  /** 題や長さが変わったテープ */
  card(card: Card): void {
    const at = this.shelf?.tapes.findIndex((t) => t.id === card.id) ?? -1;
    if (at < 0) return;
    this.shelf!.tapes[at] = card;
    this.list();
  }

  private change(to: Partial<StreamState>): void {
    this.stream.set(to);
  }

  private look(to: Partial<StreamLook>): void {
    const now = this.stream.now;
    if (now) this.change({ look: { ...now.look, ...to } });
  }

  private refresh(): void {
    if (this.shown) for (const f of this.syncs) f();
  }

  // ---- 部品 ----

  private section(title: string, ...inside: Node[]): HTMLElement {
    return el("section", "", el("h2", title), ...inside);
  }

  private check(name: string, get: () => boolean | undefined, set: (on: boolean) => void): HTMLElement {
    const box = el("input");
    box.type = "checkbox";
    box.addEventListener("change", () => set(box.checked));
    this.syncs.push(() => (box.checked = !!get()));
    return el("label", "", box, name);
  }

  private slider(name: string, range: [number, number], get: () => number | undefined, set: (to: number) => void, unit = "", off?: () => boolean): HTMLElement {
    const bar = el("input"), value = el("output");
    bar.type = "range";
    [bar.min, bar.max, bar.step] = [`${range[0]}`, `${range[1]}`, "1"];
    bar.addEventListener("input", () => set(+bar.value));
    this.syncs.push(() => {
      const now = get();
      if (now === undefined) return;
      bar.value = `${Math.round(now)}`;
      bar.disabled = !!off?.();
      value.textContent = `${Math.round(now)}${unit}`;
    });
    const row = el("label", "", el("span", name), bar, value);
    row.className = "row";
    return row;
  }

  private select<T extends string>(name: string, options: [T, string][], get: () => T | undefined, set: (to: T) => void, off?: () => boolean): HTMLElement {
    const list = el("select");
    for (const [value, text] of options) list.add(new Option(text, value));
    list.addEventListener("change", () => set(list.value as T));
    this.syncs.push(() => {
      const now = get();
      if (now !== undefined) list.value = now;
      list.disabled = !!off?.();
    });
    const row = el("label", "", el("span", name), list);
    row.className = "row";
    return row;
  }

  /** 1 つだけ選ぶボタンの並び */
  private pick<T extends string>(name: string, options: [T, string][], get: () => T | null | undefined, press: (to: T) => void): HTMLElement {
    const group = el("div");
    group.className = "pick";
    group.setAttribute("role", "group");
    group.setAttribute("aria-label", name);
    for (const [value, text] of options) {
      const b = button(text, () => press(value));
      group.append(b);
      this.syncs.push(() => b.setAttribute("aria-pressed", `${get() === value}`));
    }
    return group;
  }

  // ---- 映すもの ----

  private sources(windowed: boolean): HTMLElement {
    const source = this.pick(
      say("映すもの", "Source"),
      [["deck", say("動画", "Video")], ["line", say("カメラ・外部入力", "Camera, live input")]],
      () => this.deck?.source,
      (to) => this.link.send({ t: "source", to }),
    );
    const video = this.video(windowed), live = this.live();
    this.syncs.push(() => {
      video.hidden = this.deck?.source === "line";
      live.hidden = !video.hidden;
    });
    return this.section(say("映すもの", "Source"), source, video, live);
  }

  private video(windowed: boolean): HTMLElement {
    const playing = el("p");
    this.syncs.push(() => {
      const d = this.deck;
      if (!d) return;
      const title = this.shelf?.tapes.find((t) => t.id === d.tape)?.title;
      playing.textContent = !d.tape ? say("動画を選んでください。", "Choose a video.") : [title, `${clock(d.wound * d.seconds)} / ${clock(d.seconds)}`].filter(Boolean).join("  ");
      for (const b of this.files.querySelectorAll<HTMLElement>("button[data-id]")) b.toggleAttribute("aria-current", b.dataset.id === d.tape);
    });
    const keys = el("div");
    keys.className = "keys";
    const key = (id: DeckButton, text: string) => {
      const b = button(text, () => this.link.deck(id));
      this.syncs.push(() => (b.disabled = !this.deck?.tape));
      keys.append(b);
      return b;
    };
    key("rew", say("巻き戻し", "Rewind"));
    const play = button("", () => this.link.deck(this.deck?.mode === "play" ? "pause" : "play"));
    this.syncs.push(() => {
      play.textContent = this.deck?.mode === "play" ? say("一時停止", "Pause") : say("再生", "Play");
      play.disabled = !this.deck?.tape;
    });
    keys.append(play);
    key("ff", say("早送り", "Fast forward"));
    const stop = key("stop", say("停止", "Stop"));
    this.syncs.push(() => (stop.disabled = !PLAYING.has(this.deck?.mode ?? "") && !["ff", "rew"].includes(this.deck?.mode ?? "")));

    const url = el("input"), fetch = button("", () => {
      if (this.parcel.state === "busy") return this.link.send({ t: "unbox" });
      if (!url.value.trim()) return url.focus();
      this.expecting = true;
      this.link.send({ t: "fetch", url: url.value.trim() });
    });
    url.type = "url";
    url.placeholder = say("YouTube の URL", "YouTube URL");
    url.setAttribute("aria-label", url.placeholder);
    url.addEventListener("keydown", (e) => e.key === "Enter" && !e.isComposing && this.parcel.state !== "busy" && fetch.click());
    const order = el("p");
    this.syncs.push(() => {
      const p = this.parcel;
      fetch.textContent = p.state === "busy" ? say("やめる", "Cancel") : say("取り寄せて再生", "Download and play");
      order.textContent = p.state === "busy" ? `${p.title ?? say("取り寄せ中", "Downloading")} ${Math.floor(p.percent)}%` : p.state === "error" ? letter(p) : "";
      order.hidden = !order.textContent;
    });
    const line = el("div", "", url, fetch);
    line.className = "url";

    return el(
      "div",
      "",
      playing,
      keys,
      this.check(say("繰り返し再生", "Repeat"), () => this.stream.now?.repeat, (repeat) => this.change({ repeat })),
      this.files,
      line,
      order,
      ...(windowed ? [el("p", say("動画ファイルをウィンドウに落としても再生できます。", "You can also drop a video file on the window."))] : []),
    );
  }

  private list(): void {
    const s = this.shelf;
    if (!s) return;
    const row = (name: string, detail: string, press: () => void) => {
      const b = button("", press);
      b.append(el("span", name), el("small", detail));
      return el("li", "", b);
    };
    const rows: Node[] = [];
    if (s.parent !== null) rows.push(row(say("上のフォルダへ", "Up one folder"), s.name, () => this.link.browse(s.parent!)));
    for (const f of s.folders) rows.push(row(f.name, say("フォルダ", "Folder"), () => this.link.browse(f.path)));
    for (const t of s.tapes) {
      const li = row(t.title || t.note, t.seconds ? length(t.seconds) : "", () => {
        this.say(null);
        this.link.send({ t: "show", id: t.id });
      });
      (li.firstChild as HTMLElement).dataset.id = t.id;
      rows.push(li);
    }
    if (s.error) rows.unshift(el("li", s.error));
    this.files.replaceChildren(...rows);
    this.refresh();
  }

  private live(): HTMLElement {
    const kinds = this.pick<SourceKind>(
      say("入力の種類", "Input type"),
      [["camera", say("カメラ", "Camera")], ["window", say("ウィンドウ", "Window")], ["ndi", "NDI"], ["spout", "Spout"]],
      () => this.wall?.kind,
      // 同じ種類をもう一度押すと次へ送られるので、選んでいる途中なら何もしない
      (to) => !(this.wall?.choosing && this.wall.kind === to) && this.link.wall(to),
    );
    const status = el("p");
    const off = button(say("入力を切る", "Turn input off"), () => this.link.wall("off"));
    this.syncs.push(() => {
      const w = this.wall;
      if (!w) return;
      off.disabled = !w.source;
      status.textContent = this.condition(w);
      this.inputs.hidden = !w.choosing || !w.names.length;
      const names = JSON.stringify(w.names);
      if (names === this.names) return;
      this.names = names;
      this.inputs.replaceChildren(
        ...w.names.map((name, at) => el("li", "", button(name, () => this.link.send({ t: "pick", at, name })))),
      );
    });
    return el("div", "", kinds, status, this.inputs, this.check(say("入力の音も出す", "Play its sound"), () => this.wall?.sound, () => this.link.wall("sound")), off);
  }

  private condition(w: WallState): string {
    if (w.trouble) {
      return {
        unsupported: say("この OS では使えません。", "Not available on this OS."),
        runtime: say("NDI ランタイムが見つかりません。", "The NDI runtime was not found."),
        ffmpeg: say("ffmpeg が見つかりません。", "ffmpeg was not found."),
        failed: say("入力の一覧を読めませんでした。", "Could not list the inputs."),
      }[w.trouble];
    }
    if (w.scanning) return say("探しています。", "Searching.");
    if (w.choosing) return w.names.length ? say("映すものを選んでください。", "Choose one to show.") : say("見つかりませんでした。", "Nothing found.");
    if (!w.source) return say("入力の種類を選んでください。", "Choose an input type.");
    const name = w.name ?? "";
    return {
      waiting: say(`${name} の映像を待っています。`, `Waiting for ${name}.`),
      on: name,
      lost: say(`${name} の映像が途切れました。`, `Lost ${name}.`),
      failed: say(`${name} を開けませんでした。`, `Could not open ${name}.`),
    }[w.live ?? "waiting"];
  }

  // ---- エフェクトと画質 ----

  private effects(): HTMLElement {
    const off = () => !this.stream.now?.effect;
    const amount = (key: "wear" | "noise" | "shake" | "fade" | "tracking", name: string) =>
      this.slider(name, [0, 100], () => this.stream.now?.look[key], (v) => this.look({ [key]: v }), "", off);
    return this.section(
      say("エフェクト", "Effects"),
      this.check(say("テープの劣化を付ける", "Tape damage"), () => this.stream.now?.effect, (effect) => this.change({ effect })),
      amount("wear", say("傷み", "Wear")),
      amount("noise", say("ノイズ", "Noise")),
      amount("shake", say("揺れ", "Shake")),
      amount("fade", say("色あせ", "Fading")),
      amount("tracking", say("トラッキングのずれ", "Tracking error")),
      this.select<TapeFormat>(say("テープの種類", "Tape type"), [["vhs", "VHS"], ["svhs", "S-VHS"]], () => this.stream.now?.look.format, (format) => this.look({ format }), off),
      this.select<TapeSpeed>(say("録画の速さ", "Recording speed"), [["sp", "SP"], ["lp", "LP"], ["ep", "EP"]], () => this.stream.now?.look.speed, (speed) => this.look({ speed }), off),
      this.select<Cable>(
        say("映像の線", "Video cable"),
        [["composite", say("コンポジット", "Composite")], ["s_video", say("S 映像", "S-Video")]],
        () => this.tv?.cable ?? undefined,
        (to) => this.link.cable(to),
      ),
      this.check(say("横揺れを直す (TBC)", "Steady the lines (TBC)"), () => this.picture.now?.tbc, (tbc) => this.picture.set({ tbc })),
    );
  }

  private pictures(): HTMLElement {
    const level = (key: "brightness" | "contrast" | "color" | "tint" | "sharpness", name: string) =>
      this.slider(name, [-10, 10], () => this.picture.now?.[key], (v) => this.picture.set({ [key]: v }));
    return this.section(
      say("画質", "Picture"),
      level("brightness", say("明るさ", "Brightness")),
      level("contrast", say("コントラスト", "Contrast")),
      level("color", say("色の濃さ", "Color")),
      level("tint", say("色あい", "Tint")),
      level("sharpness", say("輪郭", "Sharpness")),
      this.select(
        say("ノイズ低減", "Noise reduction"),
        [["0", say("切", "Off")], ["1", say("弱", "Low")], ["2", say("中", "Mid")], ["3", say("強", "High")]],
        () => (this.picture.now ? `${this.picture.now.noise}` : undefined),
        (v) => this.picture.set({ noise: +v }),
      ),
      button(say("画質を標準に戻す", "Reset picture"), () => this.picture.set({ brightness: 0, contrast: 0, color: 0, tint: 0, sharpness: 0, noise: 0 })),
    );
  }

  // ---- テレビと音 ----

  private set(): HTMLElement {
    const yc = this.select<YcMode>(
      say("Y/C 分離", "Y/C separation"), [["1d", say("1 次元", "1D")], ["2d", say("2 次元", "2D")], ["3d", say("3 次元", "3D")]],
      () => this.screen.now?.yc, (to) => this.screen.set({ yc: to }),
    );
    const fit = this.select<Fit>(
      say("4:3 の映像", "4:3 picture"), [["normal", say("そのまま", "Normal")], ["zoom", say("ズーム", "Zoom")], ["full", say("フル", "Full")]],
      () => this.screen.now?.fit, (to) => this.screen.set({ fit: to }),
    );
    this.syncs.push(() => {
      yc.hidden = this.tv?.kind === "crt";
      fit.hidden = this.tv?.kind !== "wide";
    });
    return this.section(
      say("テレビ", "Television"),
      this.select<TvKind>(say("種類", "Type"), [["crt", say("ブラウン管", "CRT")], ["lcd", say("液晶 (4:3)", "LCD (4:3)")], ["wide", say("液晶 (16:9)", "LCD (16:9)")]], () => this.tv?.kind, (to) => this.link.swap(to)),
      this.select<StreamState["framing"]>(
        say("映す範囲", "Framing"), [["screen", say("画面いっぱい", "Screen only")], ["set", say("テレビの枠まで", "Whole TV")]],
        () => this.stream.now?.framing, (framing) => this.change({ framing }),
      ),
      this.slider(say("画面の明るさ", "Screen brightness"), [0, 30], () => this.screen.now?.brightness, (brightness) => this.screen.set({ brightness })),
      this.slider(say("オーバースキャン", "Overscan"), [-12, 12], () => this.screen.now?.overscan, (overscan) => this.screen.set({ overscan }), "%"),
      yc,
      fit,
      this.check(say("再生や入力の文字を出す", "Show on-screen text"), () => this.stream.now?.osd, (osd) => this.change({ osd })),
      this.check(say("部屋の灯りをつける", "Room light"), () => this.stream.now?.lamp, (lamp) => this.change({ lamp })),
    );
  }

  private sending(): HTMLElement {
    const way = (key: "ndi" | "spout", name: string, failed: string) => {
      const status = el("p");
      this.syncs.push(() => {
        const o = this.outputs?.[key];
        status.textContent = o?.state === "on" ? say(`「${o.name}」の名前で送っています。`, `Sending as “${o.name}”.`) : o?.state === "failed" ? failed : "";
        status.hidden = !status.textContent;
      });
      return [this.check(name, () => this.stream.now?.[key], (on) => this.change({ [key]: on })), status];
    };
    return this.section(
      say("ほかのアプリへ送る", "Send to other apps"),
      ...way("ndi", say("NDI (映像と音)", "NDI (video and sound)"), say("NDI で送れません。NDI ランタイムが入っているか確かめてください。", "Could not send over NDI. Check that the NDI runtime is installed.")),
      ...way("spout", say("Spout2 (映像だけ)", "Spout2 (video only)"), say("Spout2 で送れません。Spout2 は Windows だけで使えます。", "Could not send over Spout2. It works only on Windows.")),
    );
  }

  private sound(): HTMLElement {
    return this.section(
      say("音", "Sound"),
      this.slider(say("音量", "Volume"), [0, 30], () => this.screen.now?.volume, (volume) => this.screen.set({ volume, mute: false })),
      this.check(say("消音", "Mute"), () => this.screen.now?.mute, (mute) => this.screen.set({ mute })),
      this.check(say("デッキとブラウン管の動作音", "Deck and CRT noise"), () => this.stream.now?.mechanism, (mechanism) => this.change({ mechanism })),
    );
  }
}
