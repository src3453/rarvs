// reVHS - Built on the RARVS Project
//
// 部屋とカメラと手。デッキとテレビの状態は `revhs/host` から届き、ここではそれを見せて、触った結果を返す。
import "@fontsource/covered-by-your-grace/400.css";
import "@fontsource/dseg7-classic/700-italic.css";
import "./style.css";
import * as THREE from "three/webgpu";
import { RoomAudio } from "./audio.ts";
import { Cables } from "./cable.ts";
import { Cassette } from "./cassette.ts";
import { Composer } from "./composer.ts";
import { WallClock } from "./clock.ts";
import { VideoDeck } from "./deck.ts";
import { type Card, type DeckButton, type DeckState, Link, type Outputs, type ParcelState, type PictureState, type Shelf, type StreamState, TV_KINDS, type TvKind, type TvState, type WallState } from "./link.ts";
import { Flyer } from "./flyer.ts";
import { Guide } from "./guide.ts";
import { Output } from "./output.ts";
import { Parcel, letter } from "./parcel.ts";
import { Grasp, reachIn } from "./grasp.ts";
import { models } from "./model.ts";
import { createRenderer, settings } from "./quality.ts";
import { Remote } from "./remote.ts";
import { BOARD, MEMO, Room } from "./room.ts";
import { WallShelf } from "./shelf.ts";
import { Stats } from "./stats.ts";
import { StreamPanel } from "./stream.ts";
import { fonts, grain } from "./textures.ts";
import { type Touch, touchOf, touchable } from "./touch.ts";
import { Television } from "./tv.ts";
import { WallBox } from "./wall.ts";
import { say } from "./words.ts";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const view = $<HTMLCanvasElement>("room");
const hint = $<HTMLDivElement>("hint");
const note = $<HTMLDivElement>("note");
const pen = $<HTMLInputElement>("pen");
const address = $<HTMLInputElement>("address");
pen.ariaLabel = say("ラベル", "Label");
address.ariaLabel = say("YouTube の URL", "YouTube URL");

const renderer = await createRenderer(view);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(36, 1, 0.1, 80);
scene.add(camera);

// ---- 部屋に置くもの ----

// 付箋と、段ボール箱のラベルは、部屋を作るときに描く
await fonts(MEMO + say("ここに動画の URL を書く", "Write a video URL here"));
// 読み込みを待つものは、デッキ本体とつなぐ前に済ませる
const rough = await grain();
models.cassette.grain("shell", rough, 1.5);

const TV_AT = new THREE.Vector3(-3.3, BOARD + 0.164, 2.8);
const DECK_AT = new THREE.Vector3(4.05, BOARD, 2.95);
const SCREEN_AT = TV_AT.clone().add(new THREE.Vector3(0, 2.6, 1.9));
const WALL_AT = new THREE.Vector3(0.74, 5.4, 0);
const CLOCK_AT = new THREE.Vector3(10.6, 9.7, 0);
const FLYER_AT = new THREE.Vector3(-6.6, 11.2, 0.01);
const audio = new RoomAudio(
  SCREEN_AT.clone().add(new THREE.Vector3(-2.44, 0, 0)),
  SCREEN_AT.clone().add(new THREE.Vector3(2.44, 0, 0)),
  DECK_AT.clone().add(new THREE.Vector3(-0.8, 0.4, 0.6)),
);

let deckState: DeckState | null = null;
let tvState: TvState | null = null;
let wallState: WallState | null = null;
let parcelState: ParcelState = { state: "empty" };
const cards = new Map<string, Card>();

const link = new Link({
  state: onState,
  stream: onStream,
  shelf: onShelf,
  card: onCard,
  message: (text) => tell(text),
  gone: (ids) => {
    // 見えている棚から消えたときだけ、並べ直す
    if (shelf.shelf?.tapes.some((t) => ids.includes(t.id))) link.browse(shelf.shelf.path);
  },
  restock: () => {
    // 録画用テープは、一番上の棚にある
    if (shelf.shelf?.path === "") link.browse("");
  },
  reset: () => {
    // 言語とガイドの表示も、はじめに戻す
    localStorage.clear();
    location.reload();
  },
  sound: (samples, levels) => {
    audio.push(samples);
    deck.levels = levels;
  },
  stats: (s) => stats.receive(s),
  connected: onConnected,
});

const room = new Room(scene, renderer, SCREEN_AT, () => pullCord());
const televisions = TV_KINDS.map((kind) => new Television(kind, link, (at, down) => audio.key(at, down), rough));
for (const t of televisions) {
  t.group.position.copy(TV_AT);
  t.group.visible = t.kind === "crt";
  scene.add(t.group);
}
/** 台に置いてあるテレビ */
let tv = televisions[0];
const deck = new VideoDeck(link, (kind, at, down) => (kind === "relay" ? audio.relay(at) : audio.key(at, down)), rough);
deck.group.position.copy(DECK_AT);
deck.group.add(deck.cassette.group);
scene.add(deck.group);
const shelf = new WallShelf({
  pick: (card, from) => pick(card, from),
  open: (path) => {
    audio.box(shelf.group.localToWorld(new THREE.Vector3(3.5, 2.3, 1)));
    link.browse(path);
  },
  turn: () => audio.put(shelf.group.localToWorld(new THREE.Vector3(3.5, 2.3, 1))),
  busy: () => !!drag,
});
shelf.group.position.set(0.95, 6.55, 0.02);
scene.add(shelf.group);
const remote = new Remote(link, new THREE.Vector3(7.25, BOARD, 3.1), (at, down) => audio.rubber(at, down), () => toggleRemote(), rough);
scene.add(remote.group);

const cables = new Cables(
  link,
  tv.model,
  BOARD,
  rough,
  (at, into, metal) => audio.plug(at, into, metal),
  () => swapCable(),
);
scene.add(cables.group);

const wall = new WallBox(
  link,
  WALL_AT,
  BOARD,
  rough,
  { key: (at, down) => audio.key(at, down), plug: (at, into) => audio.plug(at, into, true) },
  () => go("wall"),
  () => moveWire(),
);
scene.add(wall.group);

const parcel = new Parcel();
parcel.group.position.set(9.95, 0, 2.3);
parcel.group.rotation.y = -0.1;
scene.add(parcel.group);

const clock = new WallClock();
clock.group.position.copy(CLOCK_AT);
scene.add(clock.group);

const flyer = new Flyer((kind) => link.swap(kind));
flyer.group.position.copy(FLYER_AT);
scene.add(flyer.group);

const stats = new Stats(renderer, { traffic: () => link.traffic, sound: () => audio.stats, deck: () => deckState });

// ---- 視点 ----

type ViewName = "room" | "tv" | "deck" | "inside" | "shelf" | "cable" | "parcel" | "wall" | "rear" | "clock";
const VIEWS: Record<ViewName, { at: [number, number, number]; look: [number, number, number]; width: number }> = {
  room: { at: [1.5, 8.0, 19.4], look: [1.5, 7.1, 0], width: 1.76 },
  tv: { at: [-3.3, 7.07, 11.65], look: [-3.3, 6.9, 4.6], width: 1.3 },
  deck: { at: [4.05, 6.8, 10.75], look: [4.05, 5.03, 3.75], width: 1.2 },
  inside: { at: [3.65, 9.5, 6.6], look: [3.65, 4.7, 2.75], width: 1.3 },
  // 端子と画面の両方が見えるところ
  cable: { at: [0.7, 7.3, 12.8], look: [-0.1, 5.7, 3.6], width: 1.5 },
  wall: { at: [0.74, 5.75, 4.7], look: [0.74, 5.4, 0.2], width: 1.1 },
  // デッキの裏の端子を、壁との間から見下ろす
  rear: { at: [1.62, 6.1, 0.2], look: [2.6, 4.55, 0.72], width: 1.0 },
  parcel: { at: [9.6, 7.3, 9.6], look: [9.9, 5.55, 2.6], width: 1.0 },
  // 時計と、棚に差す光の両方が見えるところ
  clock: { at: [8.6, 9.5, 9.5], look: [8.8, 9.2, 0.2], width: 1.4 },
  shelf: { at: [4.65, 8.9, 10.6], look: [4.65, 8.75, 0.9], width: 1.5 },
};
/** 液晶テレビは画面が少し高いので、そのぶん目の高さを上げる。ぎりぎりまで寄れるように、画面の面を見る */
function viewOf(name: ViewName): (typeof VIEWS)[ViewName] {
  const v = VIEWS[name];
  if (name !== "tv") return v;
  const up = tv.centre.y - televisions[0].centre.y;
  return { ...v, width: tv.kind === "wide" ? 1.62 : v.width, at: [v.at[0], v.at[1] + up, v.at[2]], look: [v.look[0], v.look[1] + up, TV_AT.z + tv.centre.z] };
}
/** 寄り引きの範囲。テレビには、画面の手前のこの距離 (1 が約 10 cm) まで寄れる */
const ZOOM = { near: 0.6, far: 1.12 }, CLOSEST = 0.8;
/** 画面の半分の幅と高さに、枠のぶんを足したもの。寄ったときに見て回れる範囲 */
const REACH = { crt: new THREE.Vector2(2.3, 1.8), lcd: new THREE.Vector2(2.3, 1.8), wide: new THREE.Vector2(2.8, 1.7) };
let where: ViewName = "room";
const eye = new THREE.Vector3(...VIEWS.room.at);
const aim = new THREE.Vector3(...VIEWS.room.look);
/** 見回したぶん (左右・上下) と、近寄ったぶん */
const turn = new THREE.Vector2();
let zoom = 1;
/** テレビに寄ったとき、画面のどこを見ているか (いつもの位置からのずれ) */
const pan = new THREE.Vector2();
const mouse = new THREE.Vector2(0, 0);
const drift = new THREE.Vector2();

function go(to: ViewName): void {
  // 離れるときは、棚の前をふさがないように蓋を閉める。中を見るときは開ける
  if (to === "inside") openLid(true);
  else if (to !== "deck") openLid(false);
  where = to;
  wall.close = to === "wall";
  audio.watch(to === "tv");
  turn.set(0, 0);
  pan.set(0, 0);
  zoom = 1;
}

function openLid(on: boolean): void {
  if (deck.opened === on) return;
  deck.opened = on;
  audio.lid(DECK_AT.clone().add(new THREE.Vector3(0, 1, 0)), on);
}

/** 寄り引きする前の、目から見ている点までの距離。細長い窓では、入りきるまで下がる */
function reach(v: (typeof VIEWS)[ViewName]): number {
  return new THREE.Vector3(...v.at).distanceTo(new THREE.Vector3(...v.look)) * Math.max(1, v.width / camera.aspect);
}

/** ホイールで寄り引きする。テレビでは、マウスの指すところへ寄っていく */
function dolly(step: number): void {
  if (where !== "tv") {
    zoom = THREE.MathUtils.clamp(zoom * Math.exp(step * 0.0006), ZOOM.near, ZOOM.far);
    return;
  }
  const full = reach(viewOf("tv")), before = zoom;
  zoom = THREE.MathUtils.clamp(zoom * Math.exp(step * 0.0012), CLOSEST / full, ZOOM.far);
  // 距離 1 のところで見える、半分の高さ
  const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2)), moved = (before - zoom) * full * half;
  // 引くにつれて、画面の真ん中に戻る
  const limit = (size: number, seen: number) => Math.max(0, size - zoom * full * half * seen);
  const x = limit(REACH[tv.kind].x, camera.aspect), y = limit(REACH[tv.kind].y, 1);
  pan.x = THREE.MathUtils.clamp(pan.x + mouse.x * camera.aspect * moved, -x, x);
  pan.y = THREE.MathUtils.clamp(pan.y - mouse.y * moved, -y, y);
}

// ---- 配信モード ----

let stream: StreamState | null = null;
const output = new Output();
/** 映しているフィールドの番号 */
let field = 0;
/** 画面のまわりに残す余白。管面の丸い角が切れないようにする */
const MARGIN = { screen: 1.015, set: 1.04 };
const measured = new Map<string, THREE.Box3>();

function onStream(s: StreamState, picture: PictureState, outputs: Outputs): void {
  const was = !!stream?.on, first = !stream;
  stream = s;
  panel.state(deckState!, tvState!, parcelState, wallState!, s, picture, outputs);
  output.want(s.on && (outputs.ndi.state === "on" || outputs.spout.state === "on"));
  audio.quiet = s.on && !s.mechanism;
  if (s.on) room.lit = s.lamp;
  if (s.on !== was) (s.on ? enterStream : leaveStream)(first);
}

function enterStream(first: boolean): void {
  stopWriting(true);
  stopAddress();
  if (grip !== "none") {
    grip = "none";
    trip = null;
    hand.group.visible = false;
    away();
  }
  remote.held = false;
  go("tv");
  note.hidden = true;
  if (!first || !guide.reopened) guide.close();
  composer.steady = true;
  view.classList.add("streaming");
  // 窓では操作の前でも鳴らせる。ブラウザでは、最初に押したときに鳴り始める
  started = true;
  void audio.start().then(() => tvState && audio.setTv(tvState.power, tvState.volume, tvState.mute, tv.kind === "crt"));
}

function leaveStream(): void {
  panel.toggle(false);
  composer.steady = false;
  view.classList.remove("streaming", "awake");
  room.lit = true;
  go("room");
}

/** テレビの正面から、画面か、テレビの全体がちょうど収まるところに置く */
function fixCamera(framing: StreamState["framing"]): void {
  const key = `${tv.kind}-${framing}`;
  let box = measured.get(key);
  if (!box) {
    tv.group.updateWorldMatrix(true, true);
    measured.set(key, (box = new THREE.Box3().setFromObject(framing === "screen" ? tv.screen : tv.group)));
  }
  const size = box.getSize(new THREE.Vector3()), centre = box.getCenter(new THREE.Vector3());
  const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2));
  aim.set(centre.x, centre.y, box.max.z);
  eye.copy(aim).z += (Math.max(size.y, size.x / camera.aspect) / 2 / half) * MARGIN[framing];
  camera.position.copy(eye);
  camera.lookAt(aim);
  camera.updateMatrixWorld();
}

function moveCamera(dt: number): void {
  if (stream?.on) return fixCamera(stream.framing);
  const v = viewOf(where);
  const k = 1 - Math.exp(-dt / 0.22);
  const look = new THREE.Vector3(...v.look);
  const at = new THREE.Vector3(...v.at).sub(look).setLength(reach(v) * zoom);
  look.x += pan.x;
  look.y += pan.y;
  drift.lerp(mouse, 1 - Math.exp(-dt / 0.35));
  const right = new THREE.Vector3(1, 0, 0);
  at.applyAxisAngle(new THREE.Vector3(0, 1, 0), -turn.x - drift.x * 0.035);
  at.applyAxisAngle(right, -turn.y - drift.y * 0.02);
  eye.lerp(at.add(look), k);
  aim.lerp(look, k);
  camera.position.copy(eye);
  camera.lookAt(aim);
  camera.updateMatrixWorld();
}

// ---- ピント ----

/** いちばん大きいぼけの半径 (画面の高さに対する割合)。部屋を見渡しているときと、何かに注目しているとき */
const SOFT = { room: 0.005, close: 0.014 };
/** 見ている点から手前と奥へ、どこまでピントが合うか。部屋では、奥の壁より手前の、台の上に合わせる */
const DEEP: Partial<Record<ViewName, [number, number]>> = { room: [5, -2], cable: [1.6, 1.6], rear: [0.5, 0.5], wall: [0.5, 0.5] };
/** 手に持ったものの、中心から端までの長さ (目に寄せる前) */
const HELD = 1.1;

/** 見ているものにピントを合わせる。手に持ったものは、奥を見ていてもぼかさない */
function focus(dt: number): void {
  if (!composer.lens) return;
  if (stream?.on) {
    composer.lens.focus(camera.near, camera.far, 0, dt);
    return;
  }
  // 近づいている途中でもぼけないように、視線の先ではなく、行き先のものまでの奥行きに合わせる
  const at = -camera.worldToLocal(new THREE.Vector3(...viewOf(where).look)).z;
  const [before, behind] = DEEP[where] ?? [0.9, 0.9];
  let near = at - before, far = at + behind;
  const include = (g: THREE.Object3D, only: boolean) => {
    const z = camera.worldToLocal(g.position.clone()).z, r = HELD * g.scale.x;
    near = Math.min(near, -z - r);
    if (only) far = -z + r;
  };
  if (remote.held) include(remote.group, false);
  if (grip !== "none") include(hand.group, grip === "look");
  const close = where !== "room" || grip === "look";
  composer.lens.focus(Math.max(camera.near, near), far, close ? SOFT.close : SOFT.room, dt);
}

// ---- 手に持ったテープ ----

const hand = new Cassette();
hand.group.visible = false;
scene.add(hand.group);
const grasp = new Grasp();
/** 手に持っている・じっくり見ている・デッキへ運んでいる・棚へ戻している */
let grip: "none" | "hold" | "look" | "carry" | "shelve" = "none";
const spin = new THREE.Vector2();
/** 手を離れてからの道のり。`from` と `turn` は目から見た値で、カメラが動いても手元から出ていく */
let trip: { t: number; from: THREE.Vector3; turn: THREE.Quaternion; size: number; sent: boolean } | null = null;
/** 抜いたばかりで、まだデッキの状態に残っているテープ */
let taken: string | null = null;

touchable(hand.group, {
  hint: () => (grip === "look" ? say("ドラッグで裏返す", "Drag to turn it over") : say("手に取って見る", "Look closer")),
  off: () => grip !== "hold" && grip !== "look",
  click: () => {
    grip = grip === "look" ? "hold" : "look";
    spin.set(0, 0);
    audio.rattle(hand.group.position);
  },
});
touchable(hand.label, {
  hint: () => (grip === "look" ? say("ラベルを書き直す", "Rewrite the label") : say("手に取って見る", "Look closer")),
  off: () => grip !== "look" && grip !== "hold",
  click: () => {
    if (grip === "look") return write();
    grip = "look";
    spin.set(0, 0);
    audio.rattle(hand.group.position);
  },
});

function pick(card: Card, from: THREE.Object3D): void {
  // 先に持っていたテープは棚へ返す
  if (grip !== "none") {
    if (grip === "carry") return;
    stopWriting(true);
  }
  hand.show(cards.get(card.id) ?? card);
  from.getWorldPosition(hand.group.position);
  from.getWorldQuaternion(hand.group.quaternion);
  hand.group.scale.setScalar(1);
  grasp.drop();
  hand.group.visible = true;
  hand.open(0);
  spin.set(0, 0);
  trip = null;
  grip = "hold";
  away();
  audio.pull(hand.group.position);
  go("room");
}

function leave(): NonNullable<typeof trip> {
  const g = hand.group;
  return { t: 0, from: camera.worldToLocal(g.position.clone()), turn: camera.quaternion.clone().invert().multiply(g.quaternion), size: g.scale.x, sent: false };
}

function insert(): void {
  if (grip !== "hold" && grip !== "look") return;
  if (deckState?.tape) {
    tell(say("デッキには、もうテープが入っています。", "There is already a tape in the deck."));
    return;
  }
  stopWriting(true);
  grip = "carry";
  trip = leave();
  if (where === "room" || where === "shelf") go("deck");
}

function shelve(): void {
  if (grip !== "hold" && grip !== "look") return;
  stopWriting(true);
  grip = "shelve";
  trip = leave();
  // 取り寄せたテープは「YouTube」の箱へ。見えていなければ、箱のある一番上の棚を出す
  if (hand.card?.ordered && !shelf.home(hand.card)) link.browse("");
}

function takeOut(): void {
  const c = deck.cassette.card;
  if (!c || deckState?.mode !== "out" || grip === "carry") return;
  hand.show(cards.get(c.id) ?? c);
  hand.wind(deckState.wound, deckState.seconds);
  deck.cassette.group.getWorldPosition(hand.group.position);
  deck.cassette.group.getWorldQuaternion(hand.group.quaternion);
  hand.group.scale.setScalar(1);
  grasp.drop();
  hand.group.visible = true;
  deck.holding = false;
  deck.cassette.group.visible = false;
  taken = c.id;
  trip = null;
  spin.set(0, 0);
  grip = "hold";
  audio.pull(hand.group.position);
  link.send({ t: "take" });
  go("room");
}

const ease = (t: number) => t * t * (3 - 2 * t);

/** テレビの正面にいるとき、目からテレビの前の面までの距離。画面のすぐ前では、手に持ったものを手元に引く */
function ahead(): number {
  const p = camera.position, front = TV_AT.z + tv.centre.z;
  // 枠は、画面より少し手前に出ている
  return p.z > front && Math.abs(p.x - TV_AT.x) < 4 ? p.z - front - 0.2 : Infinity;
}

function moveHand(dt: number): void {
  if (grip === "none") return;
  const g = hand.group;
  if (grip === "hold" || grip === "look") {
    const near = grip === "look";
    const z = near ? 3.5 : 5.4;
    const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2)) * z;
    const side = near ? 0 : -Math.min(Math.max(0, half * camera.aspect - 1.05), half * 1.0);
    const q = new THREE.Quaternion().setFromEuler(new THREE.Euler(Math.PI / 2 - (near ? 0.12 : 0.35) + spin.y, spin.x + (near ? 0 : 0.16), 0, "YXZ"));
    grasp.hold(g, camera, new THREE.Vector3(side, near ? 0 : -half + 0.56, -z), q, 1 - Math.exp(-dt / 0.10), reachIn(ahead()));
    return;
  }
  grasp.drop();
  const t = trip!;
  const from = camera.localToWorld(t.from.clone());
  const turned = camera.quaternion.clone().multiply(t.turn);
  if (grip === "carry") {
    // 口の前まで運び、まっすぐ差し込む
    t.t += dt;
    const a = ease(Math.min(1, t.t / 0.62)), b = ease(Math.min(1, Math.max(0, (t.t - 0.66) / 0.26)));
    g.position.lerpVectors(from, deck.mouth(true), a).lerp(deck.mouth(false), b);
    g.position.y += Math.sin(a * Math.PI) * 0.25;
    g.quaternion.slerpQuaternions(turned, deck.group.quaternion, a);
    g.scale.setScalar(THREE.MathUtils.lerp(t.size, 1, a));
    if (b >= 1 && !t.sent) {
      t.sent = true;
      link.send({ t: "insert", id: hand.card!.id });
    }
    return;
  }
  t.t += dt;
  const a = ease(Math.min(1, t.t / 0.5));
  const to = shelf.slot(hand.card!);
  g.position.lerpVectors(from, to, a);
  g.quaternion.slerpQuaternions(turned, new THREE.Quaternion().setFromEuler(new THREE.Euler(0, 0, -Math.PI / 2)), a);
  g.scale.setScalar(THREE.MathUtils.lerp(t.size, 1, a));
  if (t.t >= 0.55) {
    if (shelf.stow(hand.card!)) audio.box(to);
    else audio.put(to);
    grip = "none";
    trip = null;
    g.visible = false;
    away();
  }
}

let held: string | null = null;

/** 手元かデッキにあるテープを、棚から抜いておく */
function away(): void {
  // 手に持っているあいだに、本体が古い動画として消さないように知らせる
  const now = grip === "none" ? null : (hand.card?.id ?? null);
  if (now !== held) link.send({ t: "hold", id: (held = now) });
  shelf.setAway([grip === "none" ? null : hand.card?.id, deckState?.tape === taken ? null : deckState?.tape]);
}

// ---- ラベルを書く ----

let writing = false;

function write(): void {
  if (!hand.card) return;
  writing = true;
  pen.value = hand.card.title;
  pen.focus();
  hand.paint(pen.value);
}

function stopWriting(keep: boolean): void {
  if (!writing) return;
  writing = false;
  const c = hand.card;
  if (c && keep && pen.value.trim() !== c.title) link.send({ t: "label", id: c.id, text: pen.value.trim() });
  hand.paint(null);
  pen.blur();
}

pen.addEventListener("input", () => {
  if (!writing) return;
  void fonts(pen.value).then(() => writing && hand.paint(pen.value));
  audio.pen(hand.group.position);
});
pen.addEventListener("blur", () => stopWriting(true));
pen.addEventListener("keydown", (e) => {
  e.stopPropagation();
  if (e.isComposing) return;
  if (e.key === "Enter") stopWriting(true);
  if (e.key === "Escape") stopWriting(false);
});

// ---- 段ボール箱 ----

let addressing = false;

// ラベルを書いているあいだだけ出る、コピーと貼り付けのボタン (キーが使えないときのため)
const clip = document.createElement("div");
clip.id = "clip";
clip.hidden = true;
// 押しても、入力欄から抜けない
clip.addEventListener("mousedown", (e) => e.preventDefault());
document.body.append(clip);

function clipButton(text: string, press: () => void): void {
  const b = document.createElement("button");
  b.type = "button";
  b.tabIndex = -1;
  b.textContent = text;
  b.addEventListener("click", press);
  clip.append(b);
}

clipButton(say("貼り付け", "Paste"), () => void pasteAddress());
clipButton(say("コピー", "Copy"), () => {
  // 選んでいなければ、全部を写す
  if (address.selectionStart === address.selectionEnd) address.select();
  document.execCommand("copy");
});

async function pasteAddress(): Promise<void> {
  // macOS のウィンドウでは、ページから読むと確認が挟まるので、本体に頼む
  if (shell && /Mac/.test(navigator.userAgent)) return shell.postMessage("paste");
  try {
    const text = await navigator.clipboard.readText();
    // 許可を尋ねる表示に入力を取られて、書くのをやめていることがある
    if (!addressing) writeAddress();
    document.execCommand("insertText", false, text.trim());
  } catch {
    tell(say("クリップボードを読めませんでした。", "Could not read the clipboard."));
  }
}

function writeAddress(): void {
  addressing = true;
  clip.hidden = false;
  address.value = parcel.url;
  address.focus();
  // 書き直すときは、そのまま貼り付ければ入れ替わる
  address.select();
  parcel.write(address);
}

function stopAddress(): void {
  if (!addressing) return;
  addressing = false;
  clip.hidden = true;
  parcel.url = address.value.trim();
  parcel.write(null);
  address.blur();
}

for (const kind of ["input", "select", "keyup"])
  address.addEventListener(kind, () => {
    if (!addressing) return;
    void fonts(address.value).then(() => addressing && parcel.write(address));
    if (kind === "input") audio.pen(parcel.label.getWorldPosition(new THREE.Vector3()));
  });
address.addEventListener("blur", stopAddress);
address.addEventListener("keydown", (e) => {
  e.stopPropagation();
  if (e.isComposing) return;
  if (e.key === "Enter") {
    stopAddress();
    if (parcel.url) link.send({ t: "fetch", url: parcel.url });
  }
  if (e.key === "Escape") stopAddress();
});

let parcelNews = 0;
let parcelKey = "";
async function onParcel(p: ParcelState): Promise<void> {
  // 様子は 1 秒に 30 回届くので、変わったときだけ
  const key = JSON.stringify(p);
  if (key === parcelKey) return;
  parcelKey = key;
  const n = ++parcelNews;
  await fonts(letter(p));
  if (n !== parcelNews) return;
  if (!parcel.set(p)) return;
  const c = p.state === "tape" ? cards.get(p.id) : null;
  if (c) parcel.tape.show(c);
  if (p.state === "error") audio.paper(parcel.mouth);
  if (p.state !== "empty") audio.box(parcel.mouth);
}

/** 箱から出てきたテープを手に取る */
function takeParcel(): void {
  const c = parcel.tape.card;
  if (!c || parcel.state.state !== "tape" || grip === "carry") return;
  link.send({ t: "unbox" });
  if (deckState?.tape === c.id) return tell(say("このテープは、もうデッキに入っています。", "This tape is already in the deck."));
  pick(c, parcel.tape.group);
}

const near = (text: string) => (where === "parcel" ? text : say("段ボール箱に近づく", "Move closer to the cardboard box"));
touchable(parcel.group, { hint: () => near(""), click: () => go("parcel") });
touchable(parcel.label, {
  hint: () => {
    const s = parcel.state;
    if (s.state === "busy") return `${say("取り寄せ中", "On its way")} ${s.percent}%${where === "parcel" ? `\n${say("押すとやめる", "Click to cancel")}` : ""}`;
    return say("YouTube の URL を書く", "Write a YouTube URL");
  },
  click: () => {
    const close = where === "parcel";
    if (!close) go("parcel");
    if (parcel.state.state !== "busy") return writeAddress();
    if (close) link.send({ t: "unbox" });
  },
});
touchable(parcel.paper, {
  // 箱へ戻っていく途中の紙
  off: () => parcel.state.state !== "error",
  hint: () => near(say("紙を片付ける", "Put the note away")),
  click: () => {
    if (where !== "parcel") return go("parcel");
    audio.paper(parcel.mouth);
    link.send({ t: "unbox" });
  },
});
touchable(parcel.tape.group, { hint: () => `${parcel.tape.card?.title ?? ""}\n${say("テープを取り出す", "Take the tape out")}`, click: takeParcel });

// ウィンドウで動いているときは、本体が落とされたファイルを受け取る。ブラウザでは、ファイルの場所が分からない
addEventListener("dragover", (e) => e.preventDefault());
addEventListener("drop", (e) => {
  e.preventDefault();
  if (!shell && e.dataTransfer?.files.length) tell(say("ファイルを落として再生できるのは、reVHS のウィンドウだけです。", "Dropping files works only in the reVHS window."));
});

// ---- デッキ本体からの知らせ ----

const PRINTED = say("年回本時間分秒…無題", "tapes plays h min") + "SPLPEP'…0123456789";

let asked = 0;
async function onShelf(s: Shelf): Promise<void> {
  const n = ++asked;
  for (const c of s.tapes) cards.set(c.id, c);
  await fonts(PRINTED + s.name + s.folders.map((f) => f.name).join("") + s.tapes.map((t) => t.title + t.note).join(""));
  if (n !== asked) return;
  shelf.show(s);
  panel.show(s);
  away();
  if (s.error) tell(say(`この箱は開けられません。\n${s.error}`, `This box cannot be opened.\n${s.error}`));
}

async function onCard(c: Card): Promise<void> {
  cards.set(c.id, c);
  await fonts(PRINTED + c.title + c.note);
  shelf.refresh(c);
  panel.card(c);
  if (parcel.state.state === "tape" && parcel.state.id === c.id) parcel.tape.show(c);
  if (hand.card?.id === c.id) {
    hand.show(c);
    if (writing) hand.paint(pen.value);
  }
  if (deckState?.tape === c.id && taken !== c.id) deck.cassette.show(c);
}

/** 台の上のテレビを取り替える */
function place(kind: TvKind, quiet: boolean): void {
  tv.group.visible = false;
  tv = televisions.find((t) => t.kind === kind)!;
  tv.group.visible = true;
  const at = tv.group.localToWorld(tv.centre.clone());
  room.face(at);
  cables.attach(tv.model);
  flyer.set(kind);
  if (!quiet) audio.box(at);
}

function onState(d: DeckState, t: TvState, osd: string | null, p: ParcelState, w: WallState): void {
  const kind = t.kind;
  if (kind !== tv.kind) place(kind, !tvState);
  if (tvState && tvState.power !== t.power) audio.mains(SCREEN_AT, t.power, kind === "crt");
  const swapped = deckState?.tape !== d.tape;
  const changed = swapped || deckState?.mode !== d.mode;
  deckState = d;
  tvState = t;
  parcelState = p;
  wallState = w;
  deck.state = d;
  tv.setState(t, osd);
  cables.set(t.cable);
  wall.set(w);
  audio.setTv(t.power, t.volume, t.mute, kind === "crt");
  void onParcel(p);
  if (!d.tape) taken = null;
  if (!changed) return;
  const inside = !!d.tape && d.mode !== "loading" && d.tape !== taken;
  if (inside && (!deck.holding || swapped)) {
    // 手から離れて (ウィンドウに落とされたファイルなら、いきなり)、デッキに引き込まれる
    const c = cards.get(d.tape!);
    if (c) deck.cassette.show(c);
    deck.holding = true;
    if (grip !== "none" && hand.card?.id === d.tape) {
      stopWriting(true);
      grip = "none";
      trip = null;
      hand.group.visible = false;
    } else if (grip === "carry") {
      // 運んでいるあいだに、ほかのテープが入った
      grip = "hold";
      trip = null;
    }
  } else if (!inside && deck.holding) deck.holding = false;
  deck.cassette.group.visible = deck.holding;
  away();
}

let noteTimer = 0;
function tell(text: string, keep = false): void {
  clearTimeout(noteTimer);
  note.textContent = text;
  note.hidden = !!stream?.on;
  if (stream?.on) panel.say(text);
  if (!keep) noteTimer = window.setTimeout(() => (note.hidden = true), 5000);
  // 読めなかったテープは、手元に戻る
  if (grip === "carry" && trip?.sent) {
    grip = "hold";
    trip = null;
  }
}

let connected = false;
function onConnected(on: boolean): void {
  if (on) {
    connected = true;
    link.quality(settings.light);
    held = null;
    away();
    note.hidden = true;
    panel.say(null);
    link.browse(shelf?.shelf?.path ?? "");
  } else {
    tell(
      connected
        ? say("デッキとの接続が切れました。つなぎ直しています。", "Lost the deck. Reconnecting.")
        : say("デッキ本体が動いていません。\nリポジトリのフォルダで cargo run --release -p revhs を実行してください。", "The deck is not running.\nRun: cargo run --release -p revhs"),
      true,
    );
  }
}

// ---- 触るもの ----

function pullCord(): void {
  const first = !room.lit;
  room.toggle();
  void audio.start().then(() => {
    if (tvState) audio.setTv(tvState.power, tvState.volume, tvState.mute, tv.kind === "crt");
    if (first) audio.cord(room.bead.getWorldPosition(new THREE.Vector3()));
  });
  if (!first) audio.cord(room.bead.getWorldPosition(new THREE.Vector3()));
  started = true;
}
let started = false;

function swapCable(): void {
  // 部屋の全体を見ているときは、手元が見えるところまで寄る
  if (where !== "tv" && where !== "cable") go("cable");
  cables.change();
}

function moveWire(): void {
  // 端子は正面から見えないので、裏をのぞき込む
  if (where !== "rear") go("rear");
  wall.change();
}

function toggleRemote(): void {
  remote.held = !remote.held;
  audio.lift(remote.group.position, remote.held);
}

function toggleStats(): void {
  room.flip();
  audio.paper(room.note.getWorldPosition(new THREE.Vector3()));
  stats.toggle();
}

function advanceClock(): void {
  clock.turn(60);
  audio.key(CLOCK_AT, true);
}

/** 時計の中心から見た、マウスの向き。中心に近すぎれば `null` */
function clockAngle(e: PointerEvent): number | null {
  const c = CLOCK_AT.clone().project(camera);
  const x = e.clientX - ((c.x + 1) / 2) * innerWidth, y = e.clientY - ((1 - c.y) / 2) * innerHeight;
  return Math.hypot(x, y) < 12 ? null : Math.atan2(x, -y);
}

function lidPressed(): void {
  if (!deck.opened) return go("inside");
  openLid(false);
  go("deck");
}

touchable(room.note, {
  hint: () => (stats.shown ? say("デバッグ表示を消す", "Hide debug overlay") : say("デバッグ表示を出す", "Show debug overlay")),
  click: toggleStats,
});
touchable(clock.group, {
  hint: () => (where === "clock" ? `${clock.text}\n${say("クリックで 1 時間進める。ドラッグで針を回す", "Click to go 1 hour ahead, drag to turn the hands")}` : `${clock.text}\n${say("時計に近づく", "Move closer to the clock")}`),
  click: () => (where === "clock" ? advanceClock() : go("clock")),
});
touchable(clock.knob, {
  hint: () => `${clock.text}\n${where === "clock" ? say("今の時刻に合わせる", "Set to the current time") : say("時計に近づく", "Move closer to the clock")}`,
  click: () => {
    if (where !== "clock") return go("clock");
    clock.reset();
    audio.key(CLOCK_AT, true);
  },
});
for (const t of televisions)
  touchable(t.group, {
    hint: () => (where === "tv" ? "" : say("テレビに近づく", "Move closer to the TV")),
    click: () => go("tv"),
  });
touchable(deck.group, {
  hint: () => (grip === "hold" || grip === "look" ? say("テープを入れる", "Insert the tape") : where === "deck" ? "" : say("ビデオデッキに近づく", "Move closer to the deck")),
  click: () => (grip === "hold" || grip === "look" ? insert() : go("deck")),
});
touchable(deck.lid, {
  hint: () => (grip === "hold" || grip === "look" ? say("テープを入れる", "Insert the tape") : deck.opened ? say("蓋を閉める", "Close the lid") : say("蓋を開ける", "Open the lid")),
  click: () => (grip === "hold" || grip === "look" ? insert() : lidPressed()),
});
touchable(deck.cassette.group, {
  hint: () => say("テープを取り出す", "Take the tape out"),
  off: () => deckState?.mode !== "out",
  click: takeOut,
});
touchable(shelf.group, {
  hint: () => (grip === "hold" || grip === "look" ? say("棚に戻す", "Put it back") : where === "shelf" ? "" : say("棚に近づく", "Move closer to the shelf")),
  click: () => (grip === "hold" || grip === "look" ? shelve() : go("shelf")),
});

const ray = new THREE.Raycaster();

function find(e: PointerEvent): { touch: Touch | null; object: THREE.Object3D | null } {
  ray.setFromCamera(new THREE.Vector2((e.clientX / innerWidth) * 2 - 1, 1 - (e.clientY / innerHeight) * 2), camera);
  for (const h of ray.intersectObjects(scene.children, true)) {
    let shown = true;
    for (let o: THREE.Object3D | null = h.object; o; o = o.parent) shown &&= o.visible;
    if (shown) return { touch: touchOf(h.object), object: h.object };
  }
  return { touch: null, object: null };
}

let drag: { x: number; y: number; moved: boolean; touch: Touch | null; hand: boolean; clock: boolean; angle: number | null } | null = null;

function onClock(o: THREE.Object3D | null): boolean {
  for (let p = o; p; p = p.parent) if (p === clock.group) return where === "clock";
  return false;
}

function inHand(o: THREE.Object3D | null): boolean {
  for (let p = o; p; p = p.parent) if (p === hand.group) return grip === "hold" || grip === "look";
  return false;
}

view.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || drag) return;
  if (stream?.on) {
    void audio.start();
    panel.toggle();
    return;
  }
  if (writing) stopWriting(true);
  stopAddress();
  view.setPointerCapture(e.pointerId);
  const { touch, object } = find(e);
  drag = { x: e.clientX, y: e.clientY, moved: false, touch, hand: inHand(object), clock: onClock(object), angle: clockAngle(e) };
  if (started) touch?.press?.();
});

view.addEventListener("pointermove", (e) => {
  if (stream?.on) return wake();
  mouse.set((e.clientX / innerWidth) * 2 - 1, (e.clientY / innerHeight) * 2 - 1);
  if (!drag) return;
  if (!drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 6) return;
  drag.moved = true;
  if (drag.touch?.press) return;
  const [dx, dy] = [e.movementX, e.movementY];
  if (drag.hand) spin.set(spin.x + dx * 0.009, spin.y + dy * 0.009);
  else if (drag.clock) {
    // 短針をつまんで回すように、1 周で 12 時間
    const angle = clockAngle(e);
    if (angle !== null && drag.angle !== null) {
      const by = angle - drag.angle;
      clock.turn((Math.atan2(Math.sin(by), Math.cos(by)) / Math.PI) * 360);
    }
    drag.angle = angle;
  } else {
    turn.x = THREE.MathUtils.clamp(turn.x + dx * 0.0022, -0.55, 0.55);
    turn.y = THREE.MathUtils.clamp(turn.y + dy * 0.0018, -0.18, 0.22);
  }
});

function up(e: PointerEvent): void {
  const d = drag;
  if (!d || e.button > 0) return;
  drag = null;
  if (!started) return pullCord();
  if (d.touch?.press) return d.touch.release?.();
  if (d.moved || e.type === "pointercancel") return;
  if (d.touch?.click) d.touch.click();
  else back();
}
view.addEventListener("pointerup", up);
view.addEventListener("pointercancel", up);

function back(): void {
  if (grip === "look") {
    grip = "hold";
    spin.set(0, 0);
  } else if (where === "inside") go("deck");
  // 画面のすぐ前からは、まずいつもの距離に戻る
  else if (where === "tv" && zoom < ZOOM.near) go("tv");
  else go("room");
}

view.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  if (!stream?.on) back();
});

let sleep = 0;
/** 配信モードでは、マウスを動かしているあいだだけカーソルを出す */
function wake(): void {
  view.classList.add("awake");
  clearTimeout(sleep);
  sleep = window.setTimeout(() => view.classList.remove("awake"), 1500);
}

let wheel = 0;
view.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    if (stream?.on) return;
    const step = e.deltaY * (e.deltaMode === 1 ? 32 : 1);
    if (where === "shelf" || shelfUnder) {
      // 棚は、まとまった量だけ回すと次の列へ
      wheel += step;
      if (Math.abs(wheel) < 80) return;
      const moved = shelf.page(wheel);
      wheel = 0;
      if (moved || where === "shelf") return;
    }
    dolly(step);
  },
  { passive: false },
);

// 自前のウィンドウで動いているときだけある (`revhs/host/src/window.rs`)
const shell = (window as { ipc?: { postMessage(m: string): void } }).ipc;
const guide: Guide = new Guide(!!shell, audio, () => link.send({ t: "reset" }), () => panel.enter(), (kanji) => link.osd(kanji));
const panel: StreamPanel = new StreamPanel(link, !!shell, () => guide.show());

const MENU_KEYS: Record<string, DeckButton> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Backspace: "back" };

/** 配信モードでも効くキー */
const STREAM_KEYS = new Set([" ", "s", "i", "d", "arrowleft", "arrowright", "arrowup", "arrowdown"]);

addEventListener("keydown", (e) => {
  if (e.key === "F11" && shell) {
    e.preventDefault();
    if (!e.repeat) shell.postMessage("fullscreen");
    return;
  }
  // ガイドを読んでいるあいだは、部屋には触らない
  if (guide.shown) return;
  // 設定画面の部品を動かしているキーは、デッキには効かせない
  if (stream?.on && e.key === "Escape") return panel.toggle(false);
  if (e.target instanceof Element && e.target.closest("#stream")) return;
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  // メニューが画面に出ているあいだは、矢印で項目を選ぶ (押し続けると繰り返す)
  const menu = started && tvState?.power && (tvState.menu || (deckState?.menu && tvState.video)) ? MENU_KEYS[e.key] : undefined;
  if (menu) {
    e.preventDefault();
    return link.deck(menu);
  }
  if (e.repeat) return;
  if (e.key.toLowerCase() === "h") return guide.show();
  if (e.key.toLowerCase() === "b") return stream?.on ? panel.leave() : panel.enter();
  if (!started) return pullCord();
  const keys: Record<string, () => void> = {
    " ": () => link.deck(["play", "rec", "rec_pause"].includes(deckState?.mode ?? "") ? "pause" : "play"),
    o: () => link.deck("rec"),
    i: () => link.deck("source"),
    s: () => link.deck("stop"),
    ArrowLeft: () => link.deck("rew"),
    ArrowRight: () => link.deck("ff"),
    ArrowUp: () => link.tv("vol_up"),
    ArrowDown: () => link.tv("vol_down"),
    e: () => link.deck("eject"),
    Enter: () => link.deck("enter"),
    p: () => link.tv("power"),
    v: () => link.tv("input"),
    m: () => link.tv("menu"),
    r: toggleRemote,
    l: pullCord,
    c: swapCable,
    x: moveWire,
    d: toggleStats,
    t: advanceClock,
    n: () => link.swap(TV_KINDS[(TV_KINDS.indexOf(tv.kind) + 1) % TV_KINDS.length]),
    Escape: back,
    "1": () => go("room"),
    "2": () => go("tv"),
    "3": () => go("deck"),
    "4": () => go("inside"),
    "5": () => go("shelf"),
    "6": () => go("cable"),
    "7": () => go("parcel"),
    "8": () => go("wall"),
    "9": () => go("rear"),
    "0": () => go("clock"),
  };
  const f = keys[e.key.length === 1 ? e.key.toLowerCase() : e.key];
  if (!f || (stream?.on && !STREAM_KEYS.has(e.key.toLowerCase()))) return;
  e.preventDefault();
  f();
});

// GPU が切り離されると (ドライバーの更新など)、開き直すまで描けない
const lost = renderer.onDeviceLost;
renderer.onDeviceLost = (info) => {
  lost.call(renderer, info);
  tell(say("画面を描けなくなりました。reVHS を開き直してください。", "The graphics device was lost. Please reopen reVHS."), true);
};

let last: PointerEvent | null = null;
let shelfUnder = false;
view.addEventListener("pointermove", (e) => (last = e));
view.addEventListener("pointerleave", () => (last = null));

function point(): void {
  if (stream?.on) {
    composer.mark([]);
    hint.classList.remove("on");
    shelf.point(null);
    view.style.cursor = "";
    return;
  }
  if (!last || drag || last.pointerType === "touch") {
    // 押しているあいだは、そのボタンを光らせておく
    if (!last || !drag?.touch?.press) composer.mark([]);
    hint.classList.remove("on");
    if (!last) shelf.point(null);
    return;
  }
  const { touch, object } = find(last);
  shelfUnder = false;
  for (let o = object; o; o = o.parent) shelfUnder ||= o === shelf.group;
  shelf.point(started ? object : null);
  const text = started ? (touch?.hint?.() ?? "") : say("ひもを引いて、灯りをつける", "Pull the cord to light the room");
  view.style.cursor = !started || touch?.click || touch?.press ? "pointer" : "default";
  if (text) hint.textContent = text;
  // 名前の出ないもの (もう近づいているテレビなど) は、押しても何も起きないので光らせない
  composer.mark(!started ? [room.cord] : text ? (touch?.mark?.() ?? []) : []);
  hint.classList.toggle("on", !!text);
  const w = hint.offsetWidth, h = hint.offsetHeight;
  hint.style.translate = `${Math.min(innerWidth - w - 8, last.clientX + 16)}px ${last.clientY + 22 + h > innerHeight ? last.clientY - h - 12 : last.clientY + 22}px`;
}

// ---- 描く ----

const composer = new Composer(renderer, scene, camera);

let ratio = devicePixelRatio * settings.scale;
/** 自動で下げるときの下限 */
const LEAST = 0.4;
function resize(): void {
  const w = innerWidth, h = innerHeight;
  camera.aspect = w / h;
  camera.updateProjectionMatrix();
  renderer.setPixelRatio(ratio);
  renderer.setSize(w, h, false);
}
addEventListener("resize", resize);
resize();

let before = performance.now();
let slow = 0;
function draw(now: number): void {
  requestAnimationFrame(draw);
  if (output.early(now)) return;
  const raw = (now - before) / 1000;
  const dt = Math.min(0.05, Math.max(0.001, raw));
  before = now;
  stats.begin(raw * 1000);
  // 描画が追いつかない状態が続いたら、細かさを落とす
  slow = raw > 0.024 && raw < 0.2 ? slow + 1 : Math.max(0, slow - 0.5);
  if (settings.adapt && slow > 90 && ratio > LEAST) {
    ratio = Math.max(LEAST, ratio * 0.8);
    slow = 0;
    resize();
  }
  const f = link.take();
  if (f) {
    tv.show(f);
    field = f.field;
  }
  moveCamera(dt);
  moveHand(dt);
  remote.update(dt, camera, reachIn(ahead()));
  focus(dt);
  cables.update(dt);
  wall.update(dt);
  shelf.update(dt);
  parcel.update(dt);
  tv.update(dt);
  deck.update(dt);
  clock.update(dt);
  room.update(dt, tv.glow, clock.hour);
  audio.listen(camera);
  point();
  tv.scan(renderer, dt);
  composer.render(dt);
  output.capture(view, now, field);
  stats.end();
}
requestAnimationFrame(draw);
