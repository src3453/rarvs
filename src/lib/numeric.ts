// range スライダー用の Svelte アクション。
//  - 右クリック / 隣の数値表示のダブルクリック: テキストで値を直接入力
//  - Shift を押しながらドラッグ / 矢印キー: 1/10 の刻みでファインチューニング
//  - スライダー自体のダブルクリックは呼び出し側 (従来どおり既定値へ戻す) に任せる

const FINE = 0.1;

function emit(el: HTMLInputElement, v: number) {
  const step = el.step;
  el.step = "any"; // 刻みより細かい値を丸めさせない
  el.value = String(v);
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.step = step;
}

function edit(el: HTMLInputElement, anchor: HTMLElement | null) {
  if (el.disabled || document.getElementById("numeric-edit")) return;
  const r = (anchor ?? el).getBoundingClientRect();
  const box = document.createElement("input");
  box.id = "numeric-edit";
  box.type = "text";
  box.inputMode = "decimal";
  box.autocomplete = "off";
  box.name = "numeric-edit-" + Math.random().toString(36).slice(2); // 履歴の補完候補を出さない
  box.spellcheck = false;
  box.setAttribute("autocorrect", "off");
  box.setAttribute("data-lpignore", "true");
  box.value = el.value;
  Object.assign(box.style, {
    position: "fixed",
    left: `${r.left - 2}px`,
    top: `${r.top - 2}px`,
    width: `${Math.max(r.width + 4, 64)}px`,
    height: `${r.height + 4}px`,
    textAlign: anchor ? "right" : "left",
    zIndex: "10000",
    boxSizing: "border-box",
    font: "inherit",
    background: "#15161a",
    color: "#d9dbe1",
    border: "1px solid #5aa9ff",
    borderRadius: "3px",
    padding: "0 6px",
  });
  let done = false;
  const finish = (commit: boolean) => {
    if (done) return;
    done = true;
    if (commit) {
      const v = Number(box.value.trim().replace(/[０-９．－]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0xfee0)));
      if (box.value.trim() !== "" && Number.isFinite(v)) {
        emit(el, Math.min(Number(el.max), Math.max(Number(el.min), v)));
      }
    }
    box.remove();
  };
  box.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Enter") finish(true);
    else if (e.key === "Escape") finish(false);
  });
  box.addEventListener("blur", () => finish(true));
  document.body.appendChild(box);
  box.focus();
  box.select();
}

export function numeric(el: HTMLInputElement) {
  const min = () => Number(el.min || 0);
  const max = () => Number(el.max || 100);
  const step = () => (Number(el.step) > 0 ? Number(el.step) : 1);

  const val = el.parentElement?.querySelector<HTMLElement>(".val, .kval") ?? null;
  let fine: { x: number; v: number } | null = null;

  const move = (e: PointerEvent) => {
    const r = el.getBoundingClientRect();
    if (e.shiftKey) {
      if (!fine) fine = { x: e.clientX, v: Number(el.value) };
      const range = max() - min();
      let v = fine.v + ((e.clientX - fine.x) / r.width) * range * FINE;
      const q = step() * FINE;
      v = Math.round(v / q) * q;
      emit(el, Math.min(max(), Math.max(min(), Number(v.toFixed(8)))));
    } else {
      fine = null;
      const t = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
      let v = min() + t * (max() - min());
      v = min() + Math.round((v - min()) / step()) * step();
      emit(el, Math.min(max(), Math.max(min(), Number(v.toFixed(8)))));
    }
  };
  const up = (e: PointerEvent) => {
    el.releasePointerCapture(e.pointerId);
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", up);
    fine = null;
  };
  const down = (e: PointerEvent) => {
    // Shift 押下で始めたドラッグだけ自前処理 (通常ドラッグはネイティブのまま)
    if (!e.shiftKey || e.button !== 0 || el.disabled) return;
    e.preventDefault();
    el.focus();
    fine = { x: e.clientX, v: Number(el.value) };
    el.setPointerCapture(e.pointerId);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  const key = (e: KeyboardEvent) => {
    if (!e.shiftKey) return;
    const d = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[e.key as string];
    if (!d) return;
    e.preventDefault();
    const v = Number(el.value) + d * step() * FINE;
    emit(el, Math.min(max(), Math.max(min(), Number(v.toFixed(8)))));
  };
  const ctx = (e: MouseEvent) => {
    e.preventDefault();
    edit(el, val);
  };
  const valDbl = (e: MouseEvent) => {
    e.preventDefault();
    edit(el, val);
  };

  el.addEventListener("pointerdown", down);
  el.addEventListener("keydown", key);
  el.addEventListener("contextmenu", ctx);
  val?.addEventListener("dblclick", valDbl);
  val?.addEventListener("contextmenu", ctx);
  if (val) val.style.cursor = "text";

  return {
    destroy() {
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("keydown", key);
      el.removeEventListener("contextmenu", ctx);
      val?.removeEventListener("dblclick", valDbl);
      val?.removeEventListener("contextmenu", ctx);
    },
  };
}
