// 壁の棚 = ファイルブラウザ。フォルダが 1 つの棚で、動画ファイル 1 つがテープ 1 本、サブフォルダは箱になる。
import * as THREE from "three";
import { SpineTape, TAPE } from "./cassette.ts";
import type { Card, Shelf } from "./link.ts";
import { HAND, canvas, fit, hash, random, wood } from "./textures.ts";
import { touchable } from "./touch.ts";
import { length, say } from "./words.ts";

const W = 7.4, DEPTH = 1.45, TIER = 2.3, T = 0.12;
const BOX = { w: 0.66, h: 1.86, d: 1.15 };
// 1 段に入るテープは 28 本。変えたら、`revhs/host/src/library.rs` の YOUTUBE_LIMIT も合わせる
const PITCH = { tape: TAPE.h + 0.012, box: BOX.w + 0.03 };

interface Item {
  object: THREE.Object3D;
  tape: SpineTape | null;
  /** 箱なら、そのフォルダ */
  folder: string | null;
  home: THREE.Vector3;
  /** 手前に出ている量と、その行き先 */
  out: number;
  delay: number;
  dispose(): void;
}

const CJK = /[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]/;

/** 段ボール箱の正面。名前は手書きの紙に */
function drawBox(name: string): THREE.CanvasTexture {
  return canvas(264, 744, (g, w, h) => {
    const r = random(hash(name));
    g.fillStyle = "#a27c4f";
    g.fillRect(0, 0, w, h);
    for (let i = 0; i < 500; i++) {
      g.fillStyle = r() < 0.5 ? "#8b683f22" : "#c39a6722";
      g.fillRect(r() * w, r() * h, 20 + r() * 60, 1.5);
    }
    // 持ち手の穴
    g.fillStyle = "#1a120b";
    g.beginPath();
    g.roundRect(w / 2 - 50, 52, 100, 40, 20);
    g.fill();
    g.save();
    g.translate(w / 2, 420);
    g.rotate((r() - 0.5) * 0.03);
    g.fillStyle = "#eee7d4";
    g.fillRect(-86, -270, 172, 540);
    g.fillStyle = "#25211c";
    g.textAlign = "center";
    g.textBaseline = "middle";
    if (CJK.test(name)) {
      const chars = [...name];
      const size = Math.min(104, Math.max(46, 490 / chars.length));
      const n = Math.floor(490 / size);
      const shown = chars.length > n ? [...chars.slice(0, n - 1), "…"] : chars;
      g.font = `${size * 0.96}px ${HAND}`;
      shown.forEach((c, i) => {
        g.save();
        g.translate(0, (i - (shown.length - 1) / 2) * size);
        if (/[ー〜…‥「」『』（）()\-]/.test(c)) g.rotate(Math.PI / 2);
        g.fillText(c, 0, 0);
        g.restore();
      });
    } else {
      g.rotate(Math.PI / 2);
      fit(g, name, 0, 4, 500, 100, HAND, 0.42);
    }
    g.restore();
  });
}

export class WallShelf {
  readonly group = new THREE.Group();
  shelf: Shelf | null = null;
  private items: Item[] = [];
  private rack = new THREE.Group();
  private pages: { path: number[]; at: number } = { path: [0], at: 0 };
  private plate: THREE.MeshStandardMaterial;
  private pager: THREE.Mesh;
  private pagerFace: THREE.MeshStandardMaterial;
  private away = new Set<string>();
  private card = new THREE.MeshStandardMaterial({ color: "#8d6a42", roughness: 0.95 });
  private under: Item | null = null;

  constructor(
    private on: { pick(card: Card, from: THREE.Object3D): void; open(path: string): void; turn(): void; busy(): boolean },
  ) {
    const oak = new THREE.MeshStandardMaterial({ map: wood(31, [70, 42, 24], [146, 98, 58]), roughness: 0.55 });
    const add = (w: number, h: number, d: number, x: number, y: number, z: number, m: THREE.Material = oak) => {
      const o = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), m);
      o.position.set(x, y, z);
      o.castShadow = o.receiveShadow = true;
      this.group.add(o);
      return o;
    };
    // 原点は、下の段の板の左奥
    for (let i = 0; i <= 2; i++) add(W + 2 * T, T, DEPTH, W / 2, i * TIER - T / 2, DEPTH / 2);
    for (const s of [0, 1]) add(T, TIER * 2, DEPTH, s ? W + T / 2 : -T / 2, TIER, DEPTH / 2);
    add(W, TIER * 2, 0.04, W / 2, TIER, 0.02);

    // 今いる場所の札。押すと 1 つ上の棚へ
    this.plate = new THREE.MeshStandardMaterial({ roughness: 0.75 });
    const plate = new THREE.Mesh(new THREE.BoxGeometry(3.4, 0.30, 0.03), [this.card, this.card, this.card, this.card, this.plate, this.card]);
    plate.position.set(1.85, -0.20, DEPTH + 0.02);
    plate.castShadow = true;
    this.group.add(plate);
    touchable(plate, {
      hint: () => (this.shelf?.parent != null ? `${this.shelf.path}\n${say("押すと 1 つ上の棚へ", "Press to go up")}` : ""),
      click: () => {
        if (this.shelf?.parent != null) this.on.open(this.shelf.parent);
      },
    });
    // 棚に入りきらないときの、めくり札
    this.pagerFace = new THREE.MeshStandardMaterial({ roughness: 0.75 });
    this.pager = new THREE.Mesh(new THREE.BoxGeometry(1.7, 0.30, 0.03), [this.card, this.card, this.card, this.card, this.pagerFace, this.card]);
    this.pager.position.set(W - 0.9, -0.20, DEPTH + 0.02);
    this.pager.visible = false;
    this.group.add(this.pager);
    for (const s of [-1, 1]) {
      const half = new THREE.Mesh(new THREE.BoxGeometry(0.85, 0.34, 0.05), new THREE.MeshBasicMaterial({ visible: false }));
      half.position.x = s * 0.425;
      this.pager.add(half);
      touchable(half, { off: () => !this.pager.visible, hint: () => (s < 0 ? say("前の列", "Previous") : say("次の列", "Next")), click: () => this.page(s) });
    }
    this.group.add(this.rack);
  }

  show(shelf: Shelf): void {
    this.shelf = shelf;
    // どこで段と列を改めるかを、幅から決める
    const starts = [0];
    const all = [...shelf.folders.map(() => PITCH.box), ...shelf.tapes.map(() => PITCH.tape)];
    let x = 0, tier = 0;
    all.forEach((w, i) => {
      if (x + w > W) {
        x = 0;
        if (++tier === 2) {
          tier = 0;
          starts.push(i);
        }
      }
      x += w;
    });
    this.pages = { path: starts, at: 0 };
    this.fill();
    this.plate.map?.dispose();
    this.plate.map = canvas(1088, 96, (g, w, h) => {
      g.fillStyle = "#ded2b4";
      g.fillRect(0, 0, w, h);
      g.fillStyle = "#2a241c";
      g.textBaseline = "middle";
      let left = 28;
      if (shelf.parent != null) {
        g.beginPath();
        g.moveTo(58, 24);
        g.lineTo(90, 66);
        g.lineTo(26, 66);
        g.fill();
        left = 118;
      }
      const n = shelf.tapes.length;
      const count = n ? say(`${n}本`, `${n}`) : "";
      g.textAlign = "right";
      g.font = `48px ${HAND}`;
      g.fillText(count, w - 28, h / 2 + 3);
      const room = w - 60 - left - g.measureText(count).width;
      g.textAlign = "left";
      fit(g, shelf.name, left, h / 2 + 3, room, 66, HAND, 0.55);
    });
    this.plate.needsUpdate = true;
  }

  /** 次・前の列へ。動けたら true */
  page(by: number): boolean {
    const to = this.pages.at + Math.sign(by);
    if (to < 0 || to >= this.pages.path.length) return false;
    this.pages.at = to;
    this.fill();
    this.on.turn();
    return true;
  }

  private fill(): void {
    for (const i of this.items) i.dispose();
    this.items = [];
    this.under = null;
    this.rack.clear();
    const s = this.shelf!;
    const { path, at } = this.pages;
    const all = [...s.folders.map((folder) => ({ folder, card: null })), ...s.tapes.map((card) => ({ folder: null, card }))];
    const shown = all.slice(path[at], path[at + 1]);
    let x = 0, tier = 1;
    shown.forEach((e, i) => {
      const w = e.card ? PITCH.tape : PITCH.box;
      if (x + w > W) {
        x = 0;
        tier--;
      }
      const item = e.card ? this.tape(e.card) : this.box(e.folder!);
      const jitter = (random(hash(e.card?.id ?? e.folder!.path))() - 0.5) * 0.07;
      const h = e.card ? TAPE.w : BOX.h, d = e.card ? TAPE.d : BOX.d;
      item.home.set(x + w / 2, tier * TIER + h / 2, DEPTH - 0.12 - d / 2 + jitter);
      item.delay = i * 0.012;
      item.out = 1;
      item.object.visible = false;
      this.rack.add(item.object);
      this.items.push(item);
      x += w;
    });
    const n = path.length;
    this.pager.visible = n > 1;
    if (n > 1) {
      this.pagerFace.map?.dispose();
      this.pagerFace.map = canvas(544, 96, (g, w, h) => {
        g.fillStyle = "#ded2b4";
        g.fillRect(0, 0, w, h);
        for (const [dir, x0, live] of [[-1, 52, at > 0], [1, w - 52, at < n - 1]] as const) {
          g.fillStyle = live ? "#2a241c" : "#2a241c33";
          g.beginPath();
          g.moveTo(x0 + dir * 22, h / 2);
          g.lineTo(x0 - dir * 16, h / 2 - 26);
          g.lineTo(x0 - dir * 16, h / 2 + 26);
          g.fill();
        }
        g.fillStyle = "#2a241c";
        g.textAlign = "center";
        g.textBaseline = "middle";
        g.font = `52px ${HAND}`;
        g.fillText(`${at + 1} / ${n}`, w / 2, h / 2 + 3);
      });
      this.pagerFace.needsUpdate = true;
    }
  }

  private tape(card: Card): Item {
    const t = new SpineTape(card);
    t.mesh.rotation.z = -Math.PI / 2;
    const item: Item = { object: t.mesh, tape: t, folder: null, home: new THREE.Vector3(), out: 0, delay: 0, dispose: () => t.dispose() };
    touchable(t.mesh, {
      off: () => this.away.has(card.id),
      hint: () => {
        const c = t.card;
        return [c.title || say("(無題)", "(no title)"), [c.seconds ? length(c.seconds) : "", c.note].filter(Boolean).join("  ")].filter(Boolean).join("\n");
      },
      click: () => this.on.pick(t.card, t.mesh),
    });
    return item;
  }

  private box(f: { path: string; name: string }): Item {
    const face = new THREE.MeshStandardMaterial({ map: drawBox(f.name), roughness: 0.95 });
    const m = new THREE.Mesh(new THREE.BoxGeometry(BOX.w, BOX.h, BOX.d), [this.card, this.card, this.card, this.card, face, this.card]);
    m.castShadow = m.receiveShadow = true;
    const item: Item = {
      object: m,
      tape: null,
      folder: f.path,
      home: new THREE.Vector3(),
      out: 0,
      delay: 0,
      dispose: () => {
        face.map?.dispose();
        face.dispose();
        m.geometry.dispose();
      },
    };
    touchable(m, { hint: () => `${f.name}\n${say("箱を開ける", "Open the box")}`, click: () => this.on.open(f.path) });
    return item;
  }

  /** 指しているものを、少しだけ手前に出す */
  point(o: THREE.Object3D | null): void {
    this.under = this.items.find((i) => i.object === o) ?? null;
  }

  /** 棚から出ているテープ (手元かデッキにある) */
  setAway(ids: (string | null | undefined)[]): void {
    this.away = new Set(ids.filter((i): i is string => !!i));
  }

  refresh(card: Card): void {
    const i = this.shelf?.tapes.findIndex((t) => t.id === card.id) ?? -1;
    if (i >= 0) this.shelf!.tapes[i] = card;
    this.items.find((t) => t.tape?.card.id === card.id)?.tape!.update(card);
  }

  /** 今見えている列での、そのテープの場所。テープの並びになければ、フォルダの箱 */
  home(card: Card): "tape" | "box" | null {
    const i = this.place(card);
    return i ? (i.tape ? "tape" : "box") : null;
  }

  private place(card: Card): Item | undefined {
    return this.items.find((t) => t.tape?.card.id === card.id) ?? this.items.find((t) => t.folder !== null && t.folder === card.folder);
  }

  /** そのテープの場所 (部屋の座標)。今の棚になければ、棚の前 */
  slot(card: Card): THREE.Vector3 {
    const i = this.place(card);
    // 箱には中まで入れる
    const p = i ? i.home.clone().add(new THREE.Vector3(0, 0, i.tape ? 0.9 : 0)) : new THREE.Vector3(W / 2, TIER, DEPTH + 0.8);
    return this.group.localToWorld(p);
  }

  /** 箱に入れたら、箱を揺らして true */
  stow(card: Card): boolean {
    const i = this.place(card);
    if (!i || i.tape) return false;
    i.out = 0.3;
    return true;
  }

  update(dt: number): void {
    const busy = this.on.busy();
    for (const i of this.items) {
      const away = !!i.tape && this.away.has(i.tape.card.id);
      if (i.delay > 0) {
        i.delay -= dt;
        continue;
      }
      i.object.visible = !away;
      const want = i === this.under && !busy ? 0.24 : 0;
      i.out += (want - i.out) * (1 - Math.exp(-dt / 0.06));
      i.object.position.copy(i.home).z += i.out;
    }
  }
}
