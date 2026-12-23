// 部屋の隅の段ボール箱。貼ってあるラベルに YouTube の URL を書くと、取り寄せたテープが中から出てくる。
// うまくいかなかったときは、わけを書いた紙が出てくる。
import * as THREE from "three";
import { part } from "./cable.ts";
import { Cassette } from "./cassette.ts";
import type { ParcelState, Trouble } from "./link.ts";
import { models } from "./model.ts";
import { HAND, PRINT, canvas, fit } from "./textures.ts";
import { say } from "./words.ts";

/** URL を書く箱の高さ。`assets/models/parcel.glb` の形に合わせてある */
const HEIGHT = 1.9;
/** ふたが開く・閉まるのにかかる時間 [秒] */
const OPEN = 0.6, CLOSE = 0.75;

const TROUBLE: Record<Trouble, [title: string, body: string]> = {
  missing: [
    say("yt-dlp が見つかりません", "yt-dlp not found"),
    say("yt-dlp.exe を PATH に通すか、revhs.exe の隣に置いてください。", "Put yt-dlp on the PATH, or next to the reVHS executable."),
  ],
  url: [
    say("宛先が読めません", "Unreadable address"),
    say("YouTube の動画の URL を書いてください。\n例: https://youtu.be/…", "Write the URL of a YouTube video.\nExample: https://youtu.be/…"),
  ],
  live: [
    say("まだ録画できません", "Not recorded yet"),
    say("放送中か、これから始まる動画です。終わってから、もう一度頼んでください。", "This video is live or upcoming. Try again after it ends."),
  ],
  failed: [
    say("取り寄せられませんでした", "Could not get the video"),
    say("yt-dlp が古いと失敗することがあります。更新は yt-dlp -U です。", "An outdated yt-dlp may fail. Update it with yt-dlp -U."),
  ],
  unreadable: [
    say("映像を読めませんでした", "Could not read the video"),
    say("届いたファイルに映像がないか、ffmpeg と ffprobe が見つかりません。", "The file has no picture, or ffmpeg and ffprobe are missing."),
  ],
};

/** 紙に書く文字のすべて (字体を先に読み込むため) */
export function letter(p: ParcelState): string {
  if (p.state === "error") return TROUBLE[p.kind].join("") + p.detail;
  return p.state === "busy" ? (p.title ?? "") : "";
}

/** 幅に収まるように行に分ける。日本語は字ごと、英語は単語ごと。長すぎる単語は途中で切る */
function lines(g: CanvasRenderingContext2D, text: string, width: number): string[] {
  const out: string[] = [];
  for (const part of text.split("\n")) {
    let line = "";
    for (const word of part.match(/[\x21-\x7e]+|\s+|[^\x00-\x7f]/g) ?? []) {
      if (g.measureText(line + word).width <= width) {
        line += word;
        continue;
      }
      if (line.trim() && g.measureText(word).width <= width) {
        out.push(line.trimEnd());
        line = word.trimStart();
        continue;
      }
      for (const c of word) {
        if (g.measureText(line + c).width > width) {
          out.push(line);
          line = "";
        }
        line += c;
      }
    }
    out.push(line.trimEnd());
  }
  return out;
}

export class Parcel {
  readonly group: THREE.Group;
  readonly label: THREE.Object3D;
  readonly paper: THREE.Object3D;
  readonly tape = new Cassette();
  state: ParcelState = { state: "empty" };
  /** ラベルに書いてある URL */
  url = "";
  private upper: THREE.Object3D;
  /** 紙の、箱の底にあるときの高さ */
  private bottom: number;
  private flaps: { hinge: THREE.Object3D; axis: "x" | "z"; sign: number }[];
  private face = new THREE.MeshStandardMaterial({ roughness: 0.85 });
  private sheet = new THREE.MeshStandardMaterial({ roughness: 0.9, side: THREE.DoubleSide });
  /** 箱から出ているもの。様子が変わっても、紙は戻り切るまで残る */
  private content: "tape" | "error" | null = null;
  /** ふたの開き (0..1) */
  private lid = 0;
  private rise = 0;
  private time = 0;
  private drawn = "";

  constructor() {
    const model = models.parcel;
    this.group = model.group;
    this.upper = model.part("upper");
    // ふたは、前後が上、左右が下に重なる
    this.flaps = [
      { hinge: model.part("flap_back"), axis: "x", sign: -1 },
      { hinge: model.part("flap_front"), axis: "x", sign: 1 },
      { hinge: model.part("flap_left"), axis: "z", sign: 1 },
      { hinge: model.part("flap_right"), axis: "z", sign: -1 },
    ];
    this.label = model.dress("label", this.face);
    this.paper = model.dress("paper", this.sheet);
    this.bottom = this.paper.position.y;
    this.paper.visible = false;
    this.tape.group.rotation.x = Math.PI / 2 - 0.12;
    this.tape.group.visible = false;
    this.upper.add(this.tape.group);
    this.write(null);
  }

  /** 箱の口の真ん中 (部屋の座標) */
  get mouth(): THREE.Vector3 {
    return this.upper.localToWorld(new THREE.Vector3(0, HEIGHT, 0));
  }

  /** 様子が変わったら true */
  set(to: ParcelState): boolean {
    if (JSON.stringify(to) === JSON.stringify(this.state)) return false;
    const other = to.state !== this.state.state;
    this.state = to;
    if (other) {
      if (to.state === "tape" || to.state === "error") this.rise = 0;
      if (to.state === "tape") this.url = "";
      if (to.state === "error") this.drawPaper(to.kind, to.detail);
    }
    this.write(null);
    return other;
  }

  /** ラベルを描き直す。`input` は、書いている途中の入力欄 */
  write(input: HTMLInputElement | null): void {
    const s = this.state;
    const all = !!input && input.value !== "" && input.selectionStart === 0 && input.selectionEnd === input.value.length;
    const text = input ? input.value : this.url;
    const key = JSON.stringify([s, text, !!input, all]);
    if (key === this.drawn) return;
    this.drawn = key;
    this.face.map?.dispose();
    this.face.map = canvas(1140, 684, (g, w, h) => {
      g.fillStyle = "#eee7d4";
      g.fillRect(0, 0, w, h);
      g.fillStyle = "#b5352a";
      g.fillRect(0, 0, w, 104);
      g.fillStyle = "#f4efe0";
      g.textBaseline = "middle";
      g.font = `700 54px ${PRINT}`;
      g.fillText(say("ビデオ取り寄せ票", "VIDEO ORDER"), 36, 56);
      g.textAlign = "right";
      g.font = `500 38px ${PRINT}`;
      g.fillText("YouTube", w - 36, 57);
      g.textAlign = "left";
      g.fillStyle = "#6b6252";
      g.font = `500 32px ${PRINT}`;
      const busy = s.state === "busy" && !input;
      g.fillText(busy ? say("取り寄せ中", "On its way") : "URL", 40, 152);
      g.strokeStyle = "#8d836d";
      g.lineWidth = 2;
      const rows = [270, 370, 470];
      for (const y of rows) {
        g.beginPath();
        g.moveTo(40, y);
        g.lineTo(w - 40, y);
        g.stroke();
      }
      g.fillStyle = "#1c2740";
      if (busy) {
        g.font = `60px ${HAND}`;
        const shown = lines(g, s.title ?? text, w - 90);
        shown.slice(0, 3).forEach((t, i) => g.fillText(i === 2 && shown.length > 3 ? t.slice(0, -1) + "…" : t, 46, rows[i] - 38));
        g.strokeRect(40, 540, w - 260, 60);
        g.fillStyle = "#b5352a";
        g.fillRect(46, 546, ((w - 272) * s.percent) / 100, 48);
        g.fillStyle = "#1c2740";
        g.textAlign = "right";
        g.fillText(`${s.percent}%`, w - 40, 574);
        return;
      }
      g.font = `60px ${HAND}`;
      if (!text && !input) {
        g.globalAlpha = 0.5;
        fit(g, say("ここに動画の URL を書く", "Write a video URL here"), 46, rows[0] - 38, w - 90, 60, HAND);
        g.globalAlpha = 1;
      } else {
        // 長い URL は、書いている端が見えるように終わりの 3 行を出す
        const shown = lines(g, text, w - 100).slice(-3);
        shown.forEach((t, i) => {
          if (all) {
            g.fillStyle = "#9fb8d6";
            g.fillRect(42, rows[i] - 78, g.measureText(t).width + 8, 74);
            g.fillStyle = "#1c2740";
          }
          g.fillText(t, 46, rows[i] - 38);
        });
        if (input) g.fillRect(50 + g.measureText(shown[shown.length - 1]).width, rows[shown.length - 1] - 74, 4, 66);
      }
      g.fillStyle = "#6b6252";
      if (input) fit(g, say("Enter で取り寄せる", "Press Enter to order"), 40, 570, w - 80, 44, PRINT);
      else if (s.state === "tape") fit(g, say("届きました", "Delivered"), 40, 570, w - 80, 44, PRINT);
    });
    this.face.needsUpdate = true;
  }

  private drawPaper(kind: Trouble, detail: string): void {
    const [title, body] = TROUBLE[kind];
    this.sheet.map?.dispose();
    this.sheet.map = canvas(1032, 1116, (g, w, h) => {
      g.fillStyle = "#f3efe4";
      g.fillRect(0, 0, w, h);
      g.fillStyle = "#b5352a";
      g.textBaseline = "alphabetic";
      fit(g, title, 64, 150, w - 128, 84, HAND, 0.5);
      g.fillRect(64, 184, w - 128, 5);
      g.fillStyle = "#26221e";
      let y = 272;
      const put = (text: string, size: number, font: string, last: number) => {
        g.font = `${size}px ${font}`;
        for (const t of lines(g, text, w - 128)) {
          if (y > last) return;
          g.fillText(t, 64, y);
          y += size * 1.45;
        }
      };
      put(body, 56, HAND, h - 60);
      if (detail) {
        y += 30;
        g.fillStyle = "#5c564b";
        put(detail, 36, PRINT, h - 50);
      }
    });
    this.sheet.needsUpdate = true;
  }

  update(dt: number): void {
    const s = this.state.state;
    this.time += dt;
    const out = s === "tape" || s === "error";
    // テープは手に取られて消える。紙は、箱の中へ戻る
    if (out) this.content = s;
    else if (this.content === "tape" || this.rise === 0) this.content = null;
    if (!this.content) this.rise = 0;
    // 中身が戻ってから、ふたを閉める
    this.lid = THREE.MathUtils.clamp(this.lid + (out ? dt / OPEN : this.content ? 0 : -dt / CLOSE), 0, 1);
    // ふたが開いてから、中身が上がる
    if (!out) this.rise = Math.max(0, this.rise - (this.rise + 0.05) * (1 - Math.exp(-dt / 0.1)));
    else if (this.lid > 0.8) this.rise += (1 - this.rise) * (1 - Math.exp(-dt / 0.22));
    // 左右のふたは下に重なっているので、前後のふたが立ち上がってから開く。閉めるときは逆になる
    const over = part(this.lid, 0, 0.6), under = part(this.lid, 0.4, 1);
    for (const f of this.flaps) f.hinge.rotation[f.axis] = f.sign * (f.axis === "z" ? 2.3 * under : (f.sign > 0 ? 2.95 : 2.5) * over);
    // 取り寄せているあいだは、ときどき中でごそごそ動く
    const stir = s === "busy" ? Math.max(0, Math.sin(this.time * 1.7)) ** 12 : 0;
    this.upper.rotation.z = stir * 0.012 * Math.sin(this.time * 38);
    this.paper.visible = this.content === "error" && this.rise > 0;
    this.paper.position.y = this.bottom + (HEIGHT - 0.22) * this.rise;
    this.tape.group.visible = this.content === "tape" && this.rise > 0;
    this.tape.group.position.y = 0.6 + (HEIGHT + 0.2) * this.rise;
  }
}
