import type { TapeMode } from "#lib/playback.ts";

/** 動画の再生状態 [秒]。長さが分からないときは無限大 */
export type Clock = { mode: TapeMode; position: number; duration: number };

/** 画面 → ワーカー */
export type Request =
  | { type: "invoke"; id: number; cmd: string; args: string }
  | { type: "source"; kind: "camera" | "video"; name: string }
  /** カメラか動画の絵。`clock` は動画のとき */
  | { type: "picture"; bitmap: ImageBitmap; clock?: Clock }
  | { type: "camera-ended" }
  /** タブが隠れているあいだは止める */
  | { type: "visible"; visible: boolean };

/** ワーカー → 画面 */
export type Reply =
  | { type: "result"; id: number; value?: unknown; error?: string }
  | { type: "frame"; frame: ArrayBuffer }
  /** 前の `picture` を受け取ったので、次を送ってよい */
  | { type: "picture-done" }
  /** エンジンを読み込めないか、途中で止まった。このワーカーはもう動かない */
  | { type: "dead"; error: string };

/** 画面 → 書き出しのワーカー。1 回の書き出しに 1 つ使う */
export type ExportRequest =
  | {
      type: "start";
      file: File;
      /** エンジンの `set_params` の引数 */
      params: string;
      /** 保存先。null なら終わってから `done` で返す */
      target: FileSystemFileHandle | null;
    }
  | { type: "cancel" };

/** 書き出しのワーカー → 画面 */
export type ExportReply =
  | { type: "progress"; done: number; total: number }
  | { type: "done"; data: ArrayBuffer | null }
  | { type: "failed"; error: string };
