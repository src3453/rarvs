// ファイルを選ぶ・落とす・保存する。画面のコードはパスの文字列で扱うので、ファイル名をパスの代わりにする。
type Filter = { name: string; extensions: string[] };
type DropEvent = { payload: { type: "enter" | "drop"; paths: string[] } | { type: "leave" } };

const files = new Map<string, File>();
const targets = new Map<string, FileSystemFileHandle>();

function keep(file: File): string {
  files.set(file.name, file);
  return file.name;
}

export const fileAt = (path: string) => files.get(path);

/** 保存先。null ならダウンロードにする */
export const targetAt = (path: string) => targets.get(path) ?? null;

export function pickFile({ filters = [] }: { filters?: Filter[] } = {}): Promise<string | null> {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = filters.flatMap((f) => f.extensions.map((e) => `.${e}`)).join(",");
  return new Promise((resolve) => {
    input.onchange = () => resolve(input.files?.[0] ? keep(input.files[0]) : null);
    input.oncancel = () => resolve(null);
    input.click();
  });
}

/** 保存先を選ぶ。選べないブラウザでは `defaultPath` の名前でダウンロードすることにする */
export async function pickTarget({ defaultPath = "video.mp4" }: { defaultPath?: string } = {}): Promise<string | null> {
  const pick = (window as { showSaveFilePicker?: (o: object) => Promise<FileSystemFileHandle> }).showSaveFilePicker;
  targets.delete(defaultPath);
  if (!pick) return defaultPath;
  try {
    const handle = await pick({ suggestedName: defaultPath, types: [{ accept: { "video/mp4": [".mp4"] } }] });
    targets.set(handle.name, handle);
    return handle.name;
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") return null;
    return defaultPath;
  }
}

export function download(name: string, data: ArrayBuffer) {
  const url = URL.createObjectURL(new Blob([data], { type: "video/mp4" }));
  const link = document.createElement("a");
  [link.href, link.download] = [url, name];
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** ファイルのドラッグアンドドロップ */
export function onDrop(handler: (e: DropEvent) => void): () => void {
  const stop = new AbortController();
  /** 子要素の出入りでも enter と leave が届くので、数を数える */
  let depth = 0;
  const on = (name: "dragenter" | "dragover" | "dragleave" | "drop", f: (e: DragEvent) => void) =>
    window.addEventListener(
      name,
      (e) => {
        if (!e.dataTransfer?.types.includes("Files")) return;
        e.preventDefault();
        f(e);
      },
      { signal: stop.signal },
    );
  on("dragenter", () => depth++ || handler({ payload: { type: "enter", paths: [""] } }));
  on("dragover", () => {});
  on("dragleave", () => --depth || handler({ payload: { type: "leave" } }));
  on("drop", (e) => {
    depth = 0;
    handler({ payload: { type: "drop", paths: [...e.dataTransfer!.files].slice(0, 1).map(keep) } });
  });
  return () => stop.abort();
}
