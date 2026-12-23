// 部屋の隅の段ボール箱。貼ってあるラベルに YouTube の URL を書くと、取り寄せたテープが中から出てくる。
// うまくいかなかったときは、わけを書いた紙が出てくる。
import * as THREE from "three";
import { Cassette } from "./cassette.ts";
import type { ParcelState, Trouble } from "./link.ts";
import { HAND, PRINT, canvas, fit, random } from "./textures.ts";
import { say } from "./words.ts";

/** URL を書く箱と、その下に積んである箱 */
const BOX = { w: 2.3, h: 1.9, d: 2.0, y: 3.4 };
const UNDER = { w: 2.5, h: 3.4, d: 2.2 };
const WALL = 0.035;
const PAPER = { w: 1.72, h: 1.86 };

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

function cardboard(seed: number): THREE.CanvasTexture {
  return canvas(512, 512, (g, w, h) => {
    const r = random(seed);
    g.fillStyle = "#a27c4f";
    g.fillRect(0, 0, w, h);
    for (let i = 0; i < 700; i++) {
      g.fillStyle = r() < 0.5 ? "#8b683f22" : "#c39a6722";
      g.fillRect(r() * w - 40, r() * h, 30 + r() * 120, 1.5);
    }
  });
}

export class Parcel {
  readonly group = new THREE.Group();
  readonly label: THREE.Mesh;
  readonly paper: THREE.Mesh;
  readonly tape = new Cassette();
  state: ParcelState = { state: "empty" };
  /** ラベルに書いてある URL */
  url = "";
  private upper = new THREE.Group();
  private flaps: { hinge: THREE.Group; axis: "x" | "z"; sign: number }[] = [];
  private face = new THREE.MeshStandardMaterial({ roughness: 0.85 });
  private sheet = new THREE.MeshStandardMaterial({ roughness: 0.9, side: THREE.DoubleSide });
  private lid = 0;
  private rise = 0;
  private time = 0;
  private drawn = "";

  constructor() {
    const skin = new THREE.MeshStandardMaterial({ map: cardboard(71), roughness: 0.95, side: THREE.DoubleSide });
    const add = (g: THREE.BufferGeometry, m: THREE.Material, x: number, y: number, z: number, to: THREE.Object3D) => {
      const o = new THREE.Mesh(g, m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      to.add(o);
      return o;
    };
    // 下の箱は、テープで閉じたまま
    add(new THREE.BoxGeometry(UNDER.w, UNDER.h, UNDER.d), skin, 0.06, UNDER.h / 2, 0, this.group).rotation.y = 0.05;
    const tape = new THREE.MeshStandardMaterial({ color: "#b89a62", roughness: 0.35 });
    const strip = add(new THREE.BoxGeometry(0.3, 0.6, 0.004), tape, 0.06, UNDER.h - 0.3, UNDER.d / 2 + 0.002, this.group);
    strip.rotation.y = 0.05;

    // 上の箱は、口が開く
    this.upper.position.y = BOX.y;
    this.group.add(this.upper);
    const { w, h, d } = BOX;
    add(new THREE.BoxGeometry(w, WALL, d), skin, 0, WALL / 2, 0, this.upper);
    for (const s of [-1, 1]) {
      add(new THREE.BoxGeometry(w, h, WALL), skin, 0, h / 2, s * (d / 2 - WALL / 2), this.upper);
      add(new THREE.BoxGeometry(WALL, h, d - 2 * WALL), skin, s * (w / 2 - WALL / 2), h / 2, 0, this.upper);
      // ふたは、前後が上、左右が下に重なる
      const front = new THREE.Group();
      front.position.set(0, h + 0.022, s * (d / 2 - WALL / 2));
      add(new THREE.BoxGeometry(w - 0.02, 0.02, d / 2 - 0.02), skin, 0, 0, (-s * (d / 2 - 0.02)) / 2, front);
      const side = new THREE.Group();
      side.position.set(s * (w / 2 - WALL / 2), h, 0);
      add(new THREE.BoxGeometry(d / 2, 0.02, d - 0.08), skin, (-s * d) / 4, 0, 0, side);
      this.upper.add(front, side);
      this.flaps.push({ hinge: front, axis: "x", sign: s }, { hinge: side, axis: "z", sign: -s });
    }
    this.label = add(new THREE.PlaneGeometry(1.9, 1.14), this.face, 0, h * 0.5, d / 2 + 0.004, this.upper);
    this.label.castShadow = false;
    this.label.rotation.z = 0.012;

    // 紙は、少し反らせておく
    const g = new THREE.PlaneGeometry(PAPER.w, PAPER.h, 1, 12).translate(0, PAPER.h / 2, 0);
    const p = g.attributes.position;
    for (let i = 0; i < p.count; i++) p.setZ(i, -0.16 * (p.getY(i) / PAPER.h) ** 2);
    g.computeVertexNormals();
    this.paper = add(g, this.sheet, 0, 0, 0.1, this.upper);
    this.paper.visible = false;
    this.tape.group.rotation.x = Math.PI / 2 - 0.12;
    this.tape.group.visible = false;
    this.upper.add(this.tape.group);
    this.write(null);
  }

  /** 箱の口の真ん中 (部屋の座標) */
  get mouth(): THREE.Vector3 {
    return this.upper.localToWorld(new THREE.Vector3(0, BOX.h, 0));
  }

  /** 様子が変わったら true */
  set(to: ParcelState): boolean {
    if (JSON.stringify(to) === JSON.stringify(this.state)) return false;
    const other = to.state !== this.state.state;
    this.state = to;
    if (other) {
      this.rise = 0;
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
    this.lid += ((out ? 1 : 0) - this.lid) * (1 - Math.exp(-dt / (out ? 0.12 : 0.2)));
    // ふたが開いてから、中身が上がる
    if (out && this.lid > 0.6) this.rise += (1 - this.rise) * (1 - Math.exp(-dt / 0.22));
    for (const f of this.flaps) f.hinge.rotation[f.axis] = f.sign * this.lid * (f.axis === "z" ? 2.3 : f.sign > 0 ? 2.95 : 2.5);
    // 取り寄せているあいだは、ときどき中でごそごそ動く
    const stir = s === "busy" ? Math.max(0, Math.sin(this.time * 1.7)) ** 12 : 0;
    this.upper.rotation.z = stir * 0.012 * Math.sin(this.time * 38);
    this.paper.visible = s === "error" && this.rise > 0;
    this.paper.position.y = 0.03 + (BOX.h - 0.22) * this.rise;
    this.tape.group.visible = s === "tape" && this.rise > 0;
    this.tape.group.position.y = 0.6 + (BOX.h + 0.2) * this.rise;
  }
}
