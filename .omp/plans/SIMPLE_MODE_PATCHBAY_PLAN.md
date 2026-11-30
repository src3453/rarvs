# かんたんモード (接続パッチベイ) 実装計画

## Context

現状の GUI は右パネルに 30 以上のパラメータグループを並べており、どの機器がどう繋がっているかが分かりにくい。今回、カメラ・デッキ・テレビ・アンテナをイラストで並べ、モジュラーシンセのようにケーブルを差し替えられ、複数パラメータを「劣化度」「画面の揺れ」などの少数のつまみに集約した**かんたんモード**を追加する。

決定済みの前提:

- 初期表示は**かんたんモード**。最後に選んだモードを localStorage に記憶する。
- 扱う機器は**カメラ・デッキ・テレビ・アンテナの 4 つ**。DVD / LD / VCD / MUSE / W-VHS は詳細モードのまま。
- つまみは**劣化度・画面の揺れ・ノイズ・色あせ**＋接続機器に応じた**カメラの古さ・電波の弱さ**。
- FM 実変調・磁性体モデル・TBC などの**精度／性能オプションは残す**。かんたんモード内では折りたたみの「高精度オプション」に置き、詳細モードと値を共有する。
- **モード切替は表示だけ**。`params` は 1 つの共有オブジェクトで、かんたん／詳細を行き来しても値は失われない。モード切替時に params を再生成・リセットしない。
- 実装は**フロントエンドのみ**。Rust / エンジン / Params スキーマの変更は不要。既存の `Params` と `open_source` / `set_params` をそのまま使う。

## 共有モデルの原則（実装上の不変条件）

1. かんたんモードは `$state` の `params` を直接編集する。モード固有の params コピーを持たない。
2. つまみの位置は `params` から逆算した `$derived` 値。モード切替で再計算されるだけで、状態は失われない。
3. つまみを動かしたときだけ、そのつまみの**全ターゲット**を「フォーマットを反映した既定値」からの絶対値で書き込む。ターゲット外の値（他モジュール、モデル、GPU、TBC、ソルバー等）は触らない。
4. `tape.luma_model` / `tape.magnetic_model` / `tape.ja_solver` / `tape.ja_oversample` / `tbc.*` は、**高精度オプションを明示的に操作したとき以外は変更しない**。
5. モード切替・初期表示では params を変更しない。ケーブル操作とつまみ操作だけが params を変える。

## Approach

### 1. `src/lib/simple.ts`（新規）— 接続とマクロの純関数

`src/lib/params.ts` から `type Params, type Connection, type TapeFormat, type Standard, retarget, isDigitalFormat` を import する。Svelte に依存しない純関数だけを置く。

#### 接続モデル

```ts
export type TvSource = "camera" | "deck" | "antenna";
export type DeckSource = "camera" | "antenna";
export type Patch = { tvIn: TvSource; deckIn: DeckSource; cable: Connection; alt: boolean };

export function readPatch(p: Params): Patch;
export function applyPatch(p: Params, patch: Patch): void;
```

`readPatch` の推論:

```ts
const alt = p.muse.enabled || p.wvhs.enabled || p.dvd.enabled || p.ld.enabled || p.vcd.enabled;
const tvIn = p.tape.enabled
  ? (p.rf.enabled && p.rf.placement !== "before_tape" ? "antenna" : "deck")
  : (p.rf.enabled && p.rf.placement !== "before_tape" ? "antenna" : "camera");
const deckIn = p.rf.enabled && p.rf.placement !== "after_tape" ? "antenna" : "camera";
return { tvIn, deckIn, cable: p.output.connection, alt };
```

`applyPatch` は以下の真理値表どおりに**信号フラグだけ**を書く。`camera.enabled`、`tape.format`、`output.connection`、モデル系は書かない。

| tvIn | deckIn | `tape.enabled` | `rf.enabled` | `rf.placement` |
|---|---|---|---|---|
| `camera` | 無視 | `false` | `false` | 変更しない |
| `antenna` | 無視 | `false` | `true` | `after_tape` |
| `deck` | `camera` | `true` | `false` | 変更しない |
| `deck` | `antenna` | `true` | `true` | `before_tape` |

全ケースで、`isDigitalFormat(p.tape.format)` が false なら `p.encoder.enabled = true`（アナログの簡易経路にコンポジット信号が必要）。DV / Digital8 のときは `encoder.enabled` を変更しない（FireWire 取り込みの設定を壊さない）。`applyPatch` の先頭で `if (patch.alt) disableAltPaths(p)`（`muse/wvhs/dvd/ld/vcd.enabled = false`）を呼び、その後に上の表を適用する。呼び出し側は alt を意識しなくてよい。

`applyPatch` は `patch.cable` を `p.output.connection` に書き込まない。ケーブル種別はユーザーがセレクトを変えたときだけ `p.output.connection` を直接書く。`tvIn !== "deck"` のとき `output.connection` はエンジン側で無視される（`params.ts` の `connection()` が composite を返す）ため、値はそのまま保持し、デッキへ戻したときに復元される。

補助:

```ts
export function isDeckUsed(p: Params): boolean;       // p.tape.enabled || readPatch(p).tvIn === "deck"
export function isCameraUsed(p: Params): boolean;     // p.camera.enabled || tvIn==="camera" || (p.tape.enabled && deckIn==="camera")
export function isAntennaUsed(p: Params): boolean;    // tvIn==="antenna" || (p.tape.enabled && deckIn==="antenna")
export function disableAltPaths(p: Params): void;
```

#### マクロ

```ts
export type MacroId = "wear" | "noise" | "shake" | "fade" | "camera_age" | "rf_weak";
export type MacroValues = Record<MacroId, number>; // 0..100

export function macroBase(defaults: Params, p: Params): Params;
export function macroValues(p: Params, base: Params): MacroValues;
export function applyMacro(p: Params, base: Params, id: MacroId, value: number): void;
export function setTapeFormat(snap: Params, defaults: Params, format: TapeFormat, values: MacroValues): Params;
export function setStandard(snap: Params, standard: Standard): Params;
```

`macroBase(defaults, p) = retarget(defaults, p.standard, p.tape.format, true)`。返る値はつまみの**基準値**で、`params` には書き戻さない。`retarget` は `structuredClone(defaults)` を使うため、`defaults`（`$state.raw`）を渡す。`p` は proxy でも読むだけなので問題ない。

`applyMacro` は `v = clamp(value, 0, 100) / 100` とし、以下を代入する。`b` は `macroBase` の値。**モデル系のフィールドは一切変更しない**。

| つまみ | 書き込むフィールド（`b` 基準） |
|---|---|
| `wear` 劣化度 | `tape.luma_bw_mhz = b*(1-0.45v)` / `tape.chroma_bw_khz = b*(1-0.50v)` / `tape.fm_channel_mhz = b*(1-0.30v)` / `tape.dropout_rate = b+0.03v²` / `tape.dropout_length = b+60v` / `tape.crease_rate = b+2v²` / `tape.head_clog_rate = b+0.5v²` |
| `noise` ノイズ | `tape.luma_noise_ire = b+8v` / `tape.fm_noise = b+0.15v` / `tape.chroma_noise_ire = b+4v` / `tape.chroma_phase_noise_deg = b+9v` / `signal.vertical_sync.noise_ire = b+6v` / `signal.horizontal_sync.noise_ire = b+6v` / `signal.color_burst.noise_ire = b+4v` / `signal.chroma_subcarrier.noise_ire = b+6v` |
| `shake` 画面の揺れ | `transport.jitter_samples = b+2.6v` / `transport.wow_samples = b+3v` / `transport.vertical_jitter = b+0.8v` / `transport.head_switch_offset = b+14v` / `transport.tracking_error = b+0.45v` / `transport.skew_samples = b+12v` |
| `fade` 色あせ | `encoder.chroma_gain = b*(1-0.40v)` / `tape.color_under_level = b*(1-0.70v)` / `decoder.saturation = b*(1-0.25v)` / `tape.saturation_ire = b-35v`（tanh のときだけ有効。他モデルでは無害な保持値） |
| `camera_age` カメラの古さ | `camera.aging = b+0.8v` / `camera.blemishes = b+round(25v)` / `camera.registration_px = b+2.1v` / `camera.mismatch = b+0.4v` / `camera.noise_pct = b+2.2v` / `camera.burn_rate = b+0.18v` / `camera.capacitive_lag = b+0.27v` / `camera.resolution_px = b+0.5v` |
| `rf_weak` 電波の弱さ | `rf.agc_enabled = v > 0` / `rf.signal_db = b-20v` / `rf.snow_ire = b+9v` / `rf.ghost_gain = b+0.18v` / `rf.interference_ire = b+3v` / `rf.sound_beat = b+0.4v` |

`macroValues` は各つまみの**代表値**から逆算する（詳細モードで代表値を変えるとつまみも追従する。代表値以外のターゲットは、つまみを動かすまで保持される）。

```ts
const c01 = (x: number) => Math.min(1, Math.max(0, x)) * 100;
const safe = (v: number) => Math.max(1e-6, v);
return {
  wear: c01((1 - p.tape.luma_bw_mhz / safe(b.tape.luma_bw_mhz)) / 0.45),
  noise: c01(Math.max(
    (p.tape.luma_noise_ire - b.tape.luma_noise_ire) / 8,
    (p.tape.fm_noise - b.tape.fm_noise) / 0.15,
  )),
  shake: c01((p.transport.jitter_samples - b.transport.jitter_samples) / 2.6),
  fade: c01((1 - p.encoder.chroma_gain / safe(b.encoder.chroma_gain)) / 0.40),
  camera_age: c01((p.camera.aging - b.camera.aging) / 0.8),
  rf_weak: c01((p.rf.snow_ire - b.rf.snow_ire) / 9),
};
```

`setTapeFormat`:

```ts
const next = retarget(snap, snap.standard, format, true); // 既存のフォーマット動作 (FM モデルになる)
const b = macroBase(defaults, next);
for (const id of ["wear","noise","shake","fade"] as const) applyMacro(next, b, id, values[id]);
return next;
```

`setStandard`:

```ts
return retarget(snap, standard, snap.tape.format, false); // 方式で変わる値だけ (既存 setControl と同じ)
```

`setTapeFormat` は `$state.snapshot(params)`（proxy は `structuredClone` できない）と、呼び出し前に取得した `values` を受け取る。`setStandard` は snapshot だけでよい（マクロの基準値はテレビ方式に依存しないため再適用しない）。

### 2. `src/lib/Simple.svelte`（新規）— パッチベイ UI

#### Props と import

```ts
import { applyMacro, applyPatch, isAntennaUsed, isCameraUsed, isDeckUsed, macroBase, macroValues, readPatch } from "#lib/simple.ts";
import { isDigitalFormat, type Connection, type Params, type Standard, type TapeFormat } from "#lib/params.ts";
import { pOption, t } from "#lib/i18n.svelte.ts";

let { params, defaults, source, onPickFile, onOpenCamera, onSetFormat, onSetStandard } = $props<{
  params: Params; defaults: Params; source: string;
  onPickFile: () => void; onOpenCamera: () => void;
  onSetFormat: (f: TapeFormat) => void; onSetStandard: (s: Standard) => void;
}>();
```

（`disableAltPaths` は `applyPatch` の内部で呼ぶため、コンポーネントからは直接呼ばない。`Patch`, `MacroId`, `TvSource` などの型も必要に応じて import する。）

`params` は親の `$state` をそのまま受け取り、ネストしたフィールドを直接編集する（既存の詳細パネルと同じ）。全体差し替えが必要な方式／フォーマットだけ親コールバックを使う。

#### レイアウト

```
[ かんたん接続 ]  ← 見出し + 操作ヒント
[ 代替経路バナー (該当時のみ) ]
[ patch エリア ]
   [カメラ]      [アンテナ]
        \        /
         [ デッキ ]        ← 上辺中央に入力 1 個、下辺中央に出力
             |
           [ テレビ ]      ← 上辺に入力、下にケーブル種別
[ modules ]
   [デッキ: 劣化度 / 画面の揺れ / ノイズ / 色あせ + 高精度オプション]
   [カメラ: 撮像管 ON/OFF + カメラの古さ]
   [アンテナ: 電波の弱さ]
```

`patch` は `position: relative; user-select: none;`。デバイスカードは CSS grid（2 列、デッキと TV は全列）。カードは `position: relative` で、ポートは絶対配置の丸い `<button>`（`touch-action: none`、22×22px、ドラッグ中は `cursor: grabbing`）:

- `camera.out`: カメラカード右辺中央
- `antenna.out`: アンテナカード下辺中央
- `deck.in`: デッキ上辺中央。**1 つの `data-port="deck.in"`** とし、カメラ・アンテナのどちらのソースからでも差せる（両方のケーブルが同じ差込口へ曲がる）。
- `deck.out`: デッキ下辺中央
- `tv.in`: TV 上辺中央

`data-port` 属性は上記 5 つの ID。`aria-label` は「カメラ出力」「デッキ入力」など。ポートには小さいラベル（出力/入力）を付ける。

#### イラスト

各カードにインライン SVG（viewBox 120×80 目安、`fill="var(--panel)"`, `stroke="var(--muted)"` / `var(--text)` / `var(--accent)`）:

- **カメラ**: 横長ボディ、レンズ円、ファインダー、上面ハンドル、テープ扉。
- **デッキ**: 横長の VCR、カセット挿入口、蛍光表示（accent）、再生/停止/巻戻しボタン、RCA ジャック 3 個。
- **テレビ**: CRT 筐体、画面（`var(--bg)` + 走査線パターン）、チャンネルツマミ 2 個、スピーカー格子。
- **アンテナ**: マスト、八木アンテナの素子、同軸ケーブル。

外部画像は使わない（オフライン・テーマ追従・ビルド不要）。`<pattern>` の走査線は 2px 間隔、opacity 0.15。

#### ケーブル描画

`patch` 全体を覆う `<svg class="cables" aria-hidden="true">`（`position:absolute; inset:0; pointer-events:none`）。ポートの中心は `getBoundingClientRect()` から `patch` 基準の座標を測り、`portPos: Record<string,{x,y}>` に入れる。`ResizeObserver` で再測。

有効なリンク（`$derived`）。デッキ入力は `params.tape.enabled` の間は常に描く（詳細プリセットで「放送を RF で見ながら別ソースを録画」になっている状態も正しく見せるため）:

- `params.tape.enabled` のとき: `{ from: deckIn==="antenna" ? "antenna.out" : "camera.out", to: "deck.in", kind: deckIn==="antenna" ? "rf" : "composite" }`
- `tvIn === "deck"` のとき: `{ from: "deck.out", to: "tv.in", kind: params.output.connection }`
- `tvIn !== "deck"` のとき: `{ from: tvIn==="camera" ? "camera.out" : "antenna.out", to: "tv.in", kind: tvIn==="camera" ? "composite" : "rf" }`

この規則により、既定（デッキ→TV）は「カメラ→デッキ」「デッキ→TV」の 2 本、カメラ直結は「カメラ→TV」の 1 本、RF 視聴＋録画は「カメラ→デッキ」「アンテナ→TV」の 2 本になる。

パスは 3 次ベジエ:

```ts
const mid = (a.x + b.x) / 2;
`M ${a.x} ${a.y} C ${mid} ${a.y}, ${mid} ${b.y}, ${b.x} ${b.y}`
```

各ケーブルは下に太い `var(--bg)` の縁取り（幅 8）＋上に色付き（幅 5、`stroke-linecap: round`）。色:

- composite `#e8c545`（黄）
- s_video `#58c4e8`（水色）
- component `#e86a6a`（赤）
- direct `#a0e070`（緑）
- rf `#b8bcc8`（灰、幅 6）

ドラッグ中は元ポートからポインタまで破線（`stroke-dasharray: 6 5`）。

#### 接続操作（クリックとドラッグの両対応）

- 出力ポートの `onclick`: `pending` をそのポートにトグル。
- 入力ポートの `onclick`: `pending` があれば接続。`pending` がなければ何もしない。
- ドラッグ: 出力ポートの `onpointerdown` で `drag = { from, x, y, moved: false }`。`svelte:window onpointermove` で 4px 以上動いたら `moved=true`、`pending=from`、ポインタ位置を更新。`onpointerup` で `document.elementFromPoint()` から `[data-port]` を探し、有効な入力なら接続。動いていて無効なら `pending=null`。指を離した後に発火するクリックで二重トグルしないよう、`moved` のときは `suppressClick=true` とし、出力ポートの `onclick` の先頭で消費する。
- 有効な接続: `camera.out→deck.in`, `camera.out→tv.in`, `antenna.out→deck.in`, `antenna.out→tv.in`, `deck.out→tv.in`。それ以外は `cursor: not-allowed`。
- `deck.in` へ繋ぐと `tvIn` を `"deck"` にする。`tv.in` へ繋ぐと `tvIn` をソースに合わせる。`deck.out` を TV へ繋ぐと `tvIn="deck"`（`deckIn` は保持、既定 `"camera"`）。
- 切断操作はない（TV 入力は常に 1 本、デッキ入力も常に 1 本。差し替えで表現）。`pending` 中に別の出力を押すと選択が移る。Esc で `pending`/`drag` を解除。
- 接続時は `applyPatch(params, nextPatch)` を呼ぶだけ。`nextPatch` は `readPatch(params)` を基に変更し、`alt` は現在の `patch.alt` を引き継ぐ。`applyPatch` が `alt` を見て `disableAltPaths` を先に実行する。
- 接続は即座に共有 `params` を書き換える。親の既存 `$effect` が `set_params` を呼ぶのでプレビューに反映される。

#### デバイスカード内の操作

- **カメラ**
  - 入力名 `source`（空なら「映像入力なし」）。
  - ボタン「映像ファイル…」→ `onPickFile()`、「ライブカメラ…」→ `onOpenCamera()`。
  - チェックボックス「撮像管を通す」→ `params.camera.enabled`。
- **デッキ**
  - セレクト「フォーマット」: `vhs, svhs, beta, super_beta, video8, hi8`。`onchange` → `onSetFormat(value)`。現在値が `dv/digital8/custom` の場合は、その値の `<option disabled>` を先頭に足して表示できるようにする。
  - デジタル形式のときは「DV は詳細モードで設定します」と表示し、下のアナログつまみと高精度オプションを隠す（`isDigitalFormat()` を使用）。
- **テレビ**
  - セレクト「方式」: `ntsc, pal` → `onSetStandard(value)`。
  - ケーブル種別セレクト（`tvIn === "deck"` のときだけ）: `composite, s_video, component, direct` → `params.output.connection = value`。ラベルは `pOption("output.connection", value, ja)`。
  - `tvIn !== "deck"` のときは「この接続はコンポジット固定」と表示（値は変更しない）。
- **アンテナ**: 追加の操作なし。

#### モジュール（つまみ）

表示条件:

- デッキ: `isDeckUsed(params)`
- カメラ: `isCameraUsed(params)`
- アンテナ: `isAntennaUsed(params)`

各モジュールは `section.module`。つまみは横長の `<input type="range" min="0" max="100" step="1">`＋数値表示。値は `macroValues(params, base)` を `Math.round`。`oninput` で `applyMacro(params, base, id, Number(value))`。`ondblclick` で同じつまみを 0 に戻す。`title` に短い説明と「ダブルクリックで標準」。

- デッキ: 4 つ（劣化度・画面の揺れ・ノイズ・色あせ）を 2×2 グリッド。`patch.alt` の間は `disabled`。
- カメラ: 「カメラの古さ」1 つ。値 > 0 にしたら `params.camera.enabled = true`（つまみを動かしたら撮像管を自動で有効化）。`patch.alt` の間は `disabled`。
- アンテナ: 「電波の弱さ」1 つ。`patch.alt` の間は `disabled`。

`base` は `$derived(macroBase(defaults, params))`。`macroBase` は `params.standard` と `params.tape.format` だけを読むので、つまみ操作では再計算されない。

#### 高精度オプション（折りたたみ）

デッキモジュール内の `<details>`「高精度オプション（処理時間が増える）」:

- チェックボックス「FM 実変調」: `params.tape.luma_model === "fm"`。切替は `params.tape.luma_model = checked ? "fm" : "simple"`。
- セレクト「磁性体モデル」: `tanh / jiles_atherton / linear` → `params.tape.magnetic_model`。ラベルは `pOption("tape.magnetic_model", ...)`。
- `magnetic_model === "jiles_atherton"` のときだけ:
  - セレクト「J-A の解き方」: `table / exact` → `params.tape.ja_solver`。
  - セレクト「J-A オーバーサンプリング」: `x4 / x8 / x16` → `params.tape.ja_oversample`。
- チェックボックス「TBC」: `params.tbc.enabled`。
- 注記: 「ここで選んだモデル・TBC は詳細モードと共有され、かんたんモードのつまみでは変更されません」。

#### 代替経路バナー

`patch.alt` が true のとき:

- バナーに有効な経路名（MUSE / W-VHS / DVD-Video / LaserDisc / Video CD）を列挙し、「ここで接続を変えるとシンプルなアナログ経路に切り替わります」と表示。
- パッチエリアとつまみを `opacity: .45; pointer-events: none` にする。
- ボタン「シンプル接続にする」→ `applyPatch(params, { tvIn: "deck", deckIn: "camera", cable: params.output.connection, alt: true });`（`applyPatch` が `disableAltPaths` を実行する）。
- モード切替だけではバナーは出るが params は変更しない（DVD などを勝手に解除しない）。

### 3. `src/routes/+page.svelte` — モード切替と共有

- import 追加: `Simple from "#lib/Simple.svelte"`、`macroBase, macroValues, setTapeFormat, setStandard` を `simple.ts` から。
- モード状態:

```ts
const SIMPLE_KEY = "vhs-simple-mode";
let simpleMode = $state<boolean>((() => {
  try { return localStorage.getItem(SIMPLE_KEY) !== "0"; } catch { return true; }
})());
$effect(() => { try { localStorage.setItem(SIMPLE_KEY, simpleMode ? "1" : "0"); } catch {} });
```

初期値は `true`（かんたん）。`"0"` のときだけ詳細。

- ツールバー先頭（`<Menu label=...>` の前）にモード切替:

```svelte
<div class="mode-switch" role="group" aria-label={t("mode.title", "表示モード")}>
  <button class:on={simpleMode} aria-pressed={simpleMode} onclick={() => (simpleMode = true)} title={t("mode.title", "表示モード")}>
    {t("mode.simple", "かんたん")}
  </button>
  <button class:on={!simpleMode} aria-pressed={!simpleMode} onclick={() => (simpleMode = false)} title={t("mode.title", "表示モード")}>
    {t("mode.detail", "詳細")}
  </button>
</div>
```

- `main` に `class:simple={simpleMode}`。CSS:

```css
main.simple { grid-template-columns: minmax(0, 1fr) minmax(420px, 480px); }
@media (max-width: 1000px) { main.simple { grid-template-columns: minmax(0, 1fr) 400px; } }
```

`.mode-switch` は既存ツールバーのボタンと同じ border-radius 6px・1px `var(--line)` の枠。選択中は `background: var(--accent); color: #0b0d12;`、非選択は `background: var(--panel); color: var(--text);`。

- コールバック:

```ts
function setSimpleFormat(format: TapeFormat) {
  if (!params || !defaults) return;
  const values = macroValues(params, macroBase(defaults, params));
  params = setTapeFormat($state.snapshot(params) as Params, defaults, format, values);
}
function setSimpleStandard(standard: Standard) {
  if (!params) return;
  params = setStandard($state.snapshot(params) as Params, standard);
}
```

- aside の分岐:

```svelte
<aside class="panel" class:simple={simpleMode}>
  {#if simpleMode}
    {#if params && defaults}
      <Simple
        {params} {defaults}
        source={stats?.source ?? ""}
        onPickFile={openFile}
        onOpenCamera={openCamera}
        onSetFormat={setSimpleFormat}
        onSetStandard={setSimpleStandard}
      />
    {:else}
      <p class="note">{t("simple.loading", "読み込み中…")}</p>
    {/if}
  {:else}
    <!-- 既存の presets / search / groups / CRT をそのまま残す -->
  {/if}
</aside>
```

既存の `presets` ブロックと `{#if params}` 以下を `{:else}` 側へ移すだけで、詳細モードの DOM・挙動は変えない。`userOpen` / 検索 / CRT の状態はそのまま。

- **重要**: `simpleMode` の変更は `params` に触れない。`Simple` のマウント／アンマウントもしない（`{#if simpleMode}` で切り替わるが、`params` は親が保持）。つまみ位置は再マウント時に `params` から逆算されるため、値は失われない。

### 4. `src/lib/i18n/en-chrome.ts` — 文言

`chrome` オブジェクトの末尾に以下を追加する（キーは `t()` の第 1 引数）。日本語は呼び出し側に置く。

| key | ja | en |
|---|---|---|
| `mode.simple` | かんたん | Simple |
| `mode.detail` | 詳細 | Detailed |
| `mode.title` | 表示モード（パラメータは共有） | View mode (parameters are shared) |
| `simple.title` | かんたん接続 | Simple setup |
| `simple.note` | 出力→入力の順にクリックするか、ケーブルをドラッグして繋ぎ変えます。接続はすぐにプレビューへ反映されます。 | Click an output then an input, or drag a cable. Changes apply to the preview immediately. |
| `simple.loading` | 読み込み中… | Loading… |
| `simple.alt` | 別の経路（{names}）が有効です。ここで接続を変えるとシンプルなアナログ経路に切り替わります。 | Another path is active ({names}). Patching here switches to the simple analog path. |
| `simple.alt.apply` | シンプル接続にする | Use the simple path |
| `simple.camera` | カメラ | Camera |
| `simple.deck` | デッキ | VCR |
| `simple.tv` | テレビ | TV |
| `simple.antenna` | アンテナ | Antenna |
| `simple.camera.tube` | 撮像管を通す | Use the camera tube |
| `simple.camera.source` | 入力: {source} | Input: {source} |
| `simple.camera.none` | 映像入力なし | No video input |
| `simple.camera.file` | 映像ファイル… | Video file… |
| `simple.camera.live` | ライブカメラ… | Live camera… |
| `simple.deck.format` | フォーマット | Format |
| `simple.deck.digital` | DV は詳細モードで設定します | DV is configured in detailed mode |
| `simple.tv.system` | 方式 | System |
| `simple.tv.cable` | ケーブル | Cable |
| `simple.tv.compositeOnly` | この接続はコンポジット固定です | This connection is composite only |
| `simple.macro.wear` | 劣化度 | Wear |
| `simple.macro.wear.title` | 帯域・ドロップアウト・しわ・目詰まりをまとめて進める | Bandwidth, dropouts, creases and head clogs together |
| `simple.macro.shake` | 画面の揺れ | Picture shake |
| `simple.macro.shake.title` | ジッタ・ワウ・垂直揺れ・トラッキングずれをまとめて進める | Jitter, wow, vertical jitter and tracking error together |
| `simple.macro.noise` | ノイズ | Noise |
| `simple.macro.noise.title` | テープと同期信号の雑音をまとめて増やす | Tape and sync noise together |
| `simple.macro.fade` | 色あせ | Color fade |
| `simple.macro.fade.title` | 色信号の振幅・低域変換レベル・受像機の色の濃さをまとめて下げる | Chroma amplitude, color-under level and TV color together |
| `simple.macro.cameraAge` | カメラの古さ | Camera age |
| `simple.macro.cameraAge.title` | 撮像管の劣化・しみ・レジストレーションずれ・雑音をまとめて進める | Tube aging, blemishes, registration error and noise together |
| `simple.macro.rfWeak` | 電波の弱さ | Weak signal |
| `simple.macro.rfWeak.title` | スノー・ゴースト・妨害・受信レベルをまとめて悪くする | Snow, ghost, interference and signal level together |
| `simple.macro.reset` | ダブルクリックで標準 | Double-click for standard |
| `simple.accuracy` | 高精度オプション（処理時間が増える） | Accuracy options (slower) |
| `simple.accuracy.note` | FM 実変調・磁性体モデル・TBC は詳細モードと共有され、つまみでは変更されません。 | FM modulation, the magnetic model and TBC are shared with detailed mode and never changed by the knobs. |
| `simple.accuracy.fm` | FM 実変調 | Real FM modulation |
| `simple.accuracy.fm.title` | 変調→伝送路→復調を計算する（簡易ノイズモデルより遅いが正確） | Compute modulation → channel → demodulation (slower, more accurate) |
| `simple.accuracy.magnetic` | 磁性体モデル | Magnetic model |
| `simple.accuracy.solver` | J-A の解き方 | J-A solver |
| `simple.accuracy.oversample` | J-A オーバーサンプリング | J-A oversampling |
| `simple.accuracy.tbc` | TBC | TBC |
| `simple.port.out` | 出力 | Output |
| `simple.port.in` | 入力 | Input |

`output.connection` / `tape.format` / `standard` / `tape.magnetic_model` / `tape.ja_solver` / `tape.ja_oversample` の選択肢ラベルは既存の `pOption()` を使う（新しい対訳を重複して作らない）。

### 5. 変更しないもの

- `crates/**` と `src-tauri/**`（Rust 側は一切変更しない）。
- `src/lib/params.ts` の型・既定値・プリセット・`groups`（参照のみ）。
- 詳細モードの DOM 構造・検索・CRT パネル・イマーシブ。
- 既存プリセット名・OSD ラベル（追加・変更しない）。

## Critical files & anchors

| ファイル | 領域 | 理由 |
|---|---|---|
| `src/lib/simple.ts` | 新規 | 接続の真理値表とマクロ式。ここが唯一の変換定義。 |
| `src/lib/Simple.svelte` | 新規 | パッチベイ描画・ポート操作・つまみ。 |
| `src/routes/+page.svelte` | `:630` toolbar / `:815` aside / `:1059` `main` grid / `:1035` CSS vars | モード切替、aside 分岐、幅、コールバック。 |
| `src/lib/i18n/en-chrome.ts` | 末尾 | 英語文言。 |
| `src/lib/params.ts` | `:2303` `formatDiff` / `:2329` `retarget` / `:464` `Control` | フォーマット再適用と既存型。編集しない。 |

参照実装: `src/lib/Immersive.svelte:31` の props 受け取り、`src/routes/+page.svelte:815` の aside/詳細コントロール。

## Verification

前提: リポジトリ直下 `C:/Users/y2k34/remote/python/py/cv2/vhspy_next`。

1. 静的チェック（必須）:
   ```powershell
   npm run check
   npm run build
   ```
   `svelte-check` のエラー 0、`build/` が生成されること。Rust 変更なしのため `cargo check` は不要。

2. 実 GUI スモーク（`skill://rarvs-tauri-gui-params-smoke` の手順）:
   - `npm run dev -- --host 127.0.0.1 --port 1420` をサービス起動。
   - `cargo build -p rarvs-gui`（既存バイナリで可）。
   - `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` で `target/debug/rarvs-gui.exe` を起動。
   - `/json` から **RARVS のページターゲット**へ CDP 接続。`typeof window.__TAURI_INTERNALS__ === "object"` を確認。
   - 初期表示がかんたんモードで、`document.querySelectorAll("[data-port]").length === 5`、`details`（高精度オプション）が存在することを確認。
   - 数値の検証は詳細パネルの DOM をたどらず、**RARVS のページ文脈で Tauri IPC を直接呼ぶ**: `const p = await window.__TAURI_INTERNALS__.invoke("get_params")`。`$effect` の `set_params` が走るのを待つため、UI 操作の後に 150ms 待ってから取得する。これでエンジンに届いた実際の Params を検証できる。

3. 接続の検証（DOM クリックで）:
   - 初期状態: デッキモジュールが表示され、TV へデッキ出力のケーブルが描かれている。
   - `[data-port="camera.out"]` をクリック → `[data-port="tv.in"]` をクリック。`get_params` で `tape.enabled === false`、`camera` 直結のプレビューになることを確認。かんたんモードではデッキモジュールが消え、カメラモジュールが出る。
   - `[data-port="deck.out"]` → `tv.in`: `get_params` で `tape.enabled === true`。
   - `[data-port="antenna.out"]` → `deck.in`: `get_params` で `rf.enabled === true`、`rf.placement === "before_tape"`。
   - `[data-port="antenna.out"]` → `tv.in`: `get_params` で `rf.enabled === true`、`rf.placement === "after_tape"`、`tape.enabled === false`。
   - 詳細モードへ切り替え、「テープ: フォーマット」の「テープを通す」チェックが上記と一致すること（UI と共有 params の一致確認）。かんたんモードへ戻す。
   - ドラッグ: `camera.out` の中心で `pointerdown`、`tv.in` の中心へ `pointermove`、同じ位置で `pointerup` を `window` に dispatch する。クリック操作と同じく「テープを通す」OFF になること（ドラッグ経路の確認）。そのあと `deck.out` → `tv.in` をクリックしてデッキ経路へ戻す。

4. つまみの検証（VHS 既定 = アンカー 3.0 MHz / 500 kHz）:
   - デッキ接続で劣化度を 80 に設定。`get_params` で `tape.luma_bw_mhz` が `1.92`（`3.0*(1-0.45*0.8)`）、`tape.chroma_bw_khz` が `300` であること。
   - ノイズ 80 → `tape.luma_noise_ire = 8.4`、`tape.chroma_noise_ire = 4.2`。
   - 画面の揺れ 80 → `transport.jitter_samples = 2.48`、`transport.wow_samples = 2.4`。
   - 色あせ 80 → `encoder.chroma_gain = 0.68`、`tape.color_under_level = 0.044`、`decoder.saturation = 0.8`。
   - カメラの古さ 80 → `camera.aging = 0.64`、`camera.blemishes = 20`、`camera.registration_px = 2.08`、`camera.enabled = true`。
   - 電波の弱さ 80 → `rf.snow_ire = 10.2`、`rf.ghost_gain = 0.264`、`rf.signal_db = -16`、`rf.agc_enabled = true`。
   - つまみを 0 に戻すと、それぞれのアンカー値（`luma_bw 3.0` / `chroma_bw 500` / `luma_noise 2.0` / `jitter 0.4` / `chroma_gain 1.0` / `saturation_ire 50` など）に戻ること。

5. モード共有の検証:
   - 劣化度 80 → 詳細へ → かんたんへ戻る。つまみが 80 のままで、値がリセットされないこと。
   - 詳細モードで `tape.luma_bw_mhz` を 2.5 に変更 → かんたんへ戻る。劣化度が `(1-2.5/3.0)/0.45*100 ≈ 37` に追従すること（代表値からの逆算）。
   - 詳細モードで FM 実変調を ON、磁性体を J-A、TBC を ON → かんたんモードへ → つまみを動かす → 詳細へ戻る。`tape.luma_model === "fm"`、`tape.magnetic_model === "jiles_atherton"`、`tbc.enabled === true` が保持されていること（つまみはモデルを変えない）。
   - 高精度オプションの FM チェックを切り替えると、詳細モードの同じチェックに反映されること。

6. フォーマット／ケーブル種別:
   - デッキのフォーマットを S-VHS に変更。`get_params` で `tape.format === "svhs"`、`tape.luma_model === "fm"`、`output.connection === "s_video"`。かんたんモードの劣化度 80 が `5.0*(1-0.45*0.8) = 3.2` になること。
   - TV のケーブルを S 映像に変更 → `get_params` で `output.connection === "s_video"`。
   - テレビ方式を PAL に変更 → `get_params` で `standard === "pal"`、`encoder.luma_bw_mhz === 5.0`。

7. 代替経路バナー:
   - 詳細モードで DVD-Video を ON → かんたんモードへ。バナーに「DVD-Video」が出て、パッチとつまみが無効化されること。モードを往復しても DVD が勝手に OFF にならないこと。
   - 「シンプル接続にする」→ DVD が OFF、テープ／RF がシンプル接続になること。

8. 視覚確認: かんたんモードでカメラ→デッキ→TV のケーブル、アンテナ、つまみ、高精度オプションをスクリーンショットで確認。最後に CDP タブを閉じ、`taskkill /F /IM rarvs-gui.exe`、dev サービス停止、スクリーンショット削除（スキルの後片付け）。

## Assumptions & contingencies

- **初期モード**: 初回はかんたん。`vhs-simple-mode` に `"1"/"0"` を保存し、次回以降は最後の選択を復元する。保存値がない／読めない場合はかんたん。
- **接続モデル**: エンジンは線形パイプラインなので、TV 入力は常に 1 本（カメラ／デッキ／アンテナのどれか）、デッキ入力も常に 1 本（カメラ／アンテナ）。空のポートは作らない。切断は「差し替え」で表現する。もし「TV を未接続にしたい」という要望が出たら、TV 入力を `null` にできるよう `Patch.tvIn` を拡張する（今回は不要）。
- **つまみの上書き**: つまみを動かすと、そのつまみの全ターゲットがアンカー基準の絶対値で置き換わる。詳細モードで同じターゲットを個別に調整していた場合、その値は上書きされる。ターゲット外の値は保持される。この挙動はつまみの `title` と高精度オプションの注記に書く。
- **モデル保持**: `luma_model` / `magnetic_model` / `ja_*` / `tbc.*` はつまみでは変更しない。FM 実変調などの精度オプションは、かんたんモードの折りたたみと詳細モードの両方から操作でき、値を共有する。
- **DV / デジタル形式**: 詳細モードで DV を選んだ状態でかんたんモードに入ると、デッキは DV 表示になり、アナログつまみと高精度オプションは隠れる。フォーマットをアナログに戻せばつまみが復帰する。DV の詳細設定は詳細モードで行う。
- **代替経路**: MUSE / W-VHS / DVD / LD / VCD が有効な間は、かんたんモードのパッチ操作を無効化してバナーを出す。モード切替だけでは解除しない。解除はバナーの明示的なボタンのみ（`applyPatch` 内の `disableAltPaths` は、無効化をすり抜けた場合の保険）。
- **`source` の文言**: `stats.source` はバックエンドが日本語で返す既存文字列。英語ロケールでもそのまま表示する（ステータス行と同じ扱い）。新しい対訳は付けない。
- **数値の丸め**: つまみは 0..100 の整数。`applyMacro` 内の `camera.blemishes` は `Math.round`。それ以外は浮動小数のまま（詳細スライダーの step に丸めない）。
