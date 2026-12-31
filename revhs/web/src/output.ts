// 配信モードの映像を、NDI と Spout2 で送るためにデッキ本体へ渡す。
// 部屋の描画面だけを写すので、その上に重ねた設定画面や知らせは入らない。

/** 送る間隔 [ミリ秒]。1 フィールドぶん */
const EVERY = 1001 / 60;
/** 送る幅の上限 [画素]。これより大きい窓は、縮めて送る */
const MOST = 1920;
/** ほかの画面が送っていたら、代われるか確かめる間隔 [ミリ秒] */
const RETRY = 3000;
/** 同時に送りかけにしてよい枚数。読み戻しと送信を重ねて、大きい絵でも間に合わせる */
const FLYING = 3;

/**
 * RGB を、色だけ縦横半分の細かさにした YUV (BT.709、全域) に詰める。RGBA のままでは、1920×1080 を毎フィールド送りきれない。
 * 上から `h` 行が輝度、残りの `h / 2` 行は左半分が U、右半分が V。1 画素に 4 つずつ入れる。戻すのは `revhs/host/src/output.rs`
 */
const PACK = `#version 300 es
precision highp float;
uniform sampler2D source;
uniform vec2 from;
uniform float scale;
uniform ivec2 size;
out vec4 color;
vec3 at(vec2 p, float r) {
  vec2 all = vec2(textureSize(source, 0));
  // 縮めるときは、間を飛ばさないように 4 か所を混ぜる
  if (scale <= 1.0) return texture(source, (p + from) / all).rgb;
  vec3 sum = vec3(0.0);
  for (int i = 0; i < 4; i++) sum += texture(source, ((p + r * vec2(i % 2 * 2 - 1, i / 2 * 2 - 1)) * scale + from) / all).rgb;
  return sum / 4.0;
}
float luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  int half_ = size.x / 8;
  vec4 four;
  for (int i = 0; i < 4; i++) {
    if (p.y < size.y) {
      four[i] = luma(at(vec2(p.x * 4 + i, p.y) + 0.5, 0.25));
    } else {
      bool v = p.x >= half_;
      vec3 c = at(vec2((v ? p.x - half_ : p.x) * 4 + i, p.y - size.y) * 2.0 + 1.0, 0.5);
      four[i] = (v ? (c.r - luma(c)) / 1.5748 : (c.b - luma(c)) / 1.8556) + 128.0 / 255.0;
    }
  }
  color = four;
}`;

/**
 * 絵を読み戻して送る Worker の中身。文字列にして渡すので、外の変数や関数は使えない。`pack` は `PACK`。
 *
 * 受け取るもの: `{ open: 接続先, most, retry }`、`{ close: true }`、`{ frame, field }`。返すもの: つながっているか (真偽)、1 枚片付いた (`"done"`)
 */
function sender(pack: string): void {
  let ws: WebSocket | null = null, wanted: { open: string; most: number; retry: number } | null = null;
  let gl: WebGL2RenderingContext | null = null, program: WebGLProgram | null = null;
  /** 前の絵を送り終えるまで。追い越さないように、順に送る */
  let before: Promise<void> = Promise.resolve();
  const connect = () => {
    if (!wanted || ws) return;
    const s = (ws = new WebSocket(wanted.open));
    // 断られたときは、つながってすぐに切れる。受け入れられると、1 通届く
    s.onmessage = () => self.postMessage(true);
    s.onclose = () => {
      if (ws === s) ws = null;
      self.postMessage(false);
      if (wanted) setTimeout(connect, wanted.retry);
    };
  };
  const prepare = () => {
    const g = new OffscreenCanvas(1, 1).getContext("webgl2", { alpha: true, antialias: false, depth: false })!;
    const p = g.createProgram()!;
    for (const [kind, text] of [[g.VERTEX_SHADER, "#version 300 es\nvoid main() { gl_Position = vec4(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0, 0.0, 1.0); }"], [g.FRAGMENT_SHADER, pack]] as const) {
      const s = g.createShader(kind)!;
      g.shaderSource(s, text);
      g.compileShader(s);
      if (!g.getShaderParameter(s, g.COMPILE_STATUS)) throw new Error(g.getShaderInfoLog(s) ?? "");
      g.attachShader(p, s);
    }
    g.linkProgram(p);
    if (!g.getProgramParameter(p, g.LINK_STATUS)) throw new Error(g.getProgramInfoLog(p) ?? "");
    g.useProgram(p);
    g.bindTexture(g.TEXTURE_2D, g.createTexture());
    for (const k of [g.TEXTURE_MIN_FILTER, g.TEXTURE_MAG_FILTER]) g.texParameteri(g.TEXTURE_2D, k, g.LINEAR);
    for (const k of [g.TEXTURE_WRAP_S, g.TEXTURE_WRAP_T]) g.texParameteri(g.TEXTURE_2D, k, g.CLAMP_TO_EDGE);
    program = p;
    return g;
  };
  const read = async (frame: VideoFrame, field: number) => {
    const g = (gl ??= prepare()), at = (name: string) => g.getUniformLocation(program!, name);
    const step = Math.max(1, frame.displayWidth / wanted!.most);
    // 詰め方の都合で、幅は 8、高さは 2 の倍数にそろえる。余りは両端から切る
    const w = Math.floor(frame.displayWidth / step / 8) * 8, h = Math.floor(frame.displayHeight / step / 2) * 2;
    const from = [frame.displayWidth - w * step, frame.displayHeight - h * step].map((v) => Math.floor(v / 2));
    const [cols, rows] = [w / 4, (h * 3) / 2];
    if (g.canvas.width !== cols || g.canvas.height !== rows) {
      g.canvas.width = cols;
      g.canvas.height = rows;
      g.viewport(0, 0, cols, rows);
    }
    g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, frame);
    frame.close();
    g.uniform2f(at("from"), from[0]!, from[1]!);
    g.uniform1f(at("scale"), step);
    g.uniform2i(at("size"), w, h);
    g.drawArrays(g.TRIANGLES, 0, 3);
    // GPU が描き終えるのを待たずに読み戻しを頼み、できてから受け取る
    const pixels = g.createBuffer();
    g.bindBuffer(g.PIXEL_PACK_BUFFER, pixels);
    g.bufferData(g.PIXEL_PACK_BUFFER, cols * rows * 4, g.STREAM_READ);
    g.readPixels(0, 0, cols, rows, g.RGBA, g.UNSIGNED_BYTE, 0);
    g.bindBuffer(g.PIXEL_PACK_BUFFER, null);
    const done = g.fenceSync(g.SYNC_GPU_COMMANDS_COMPLETE, 0)!;
    g.flush();
    while (g.clientWaitSync(done, 0, 0) === g.TIMEOUT_EXPIRED) await new Promise((r) => setTimeout(r, 1));
    g.deleteSync(done);
    const out = new Uint8Array(8 + cols * rows * 4), head = new DataView(out.buffer);
    head.setUint16(0, w, true);
    head.setUint16(2, h, true);
    head.setUint32(4, field, true);
    g.bindBuffer(g.PIXEL_PACK_BUFFER, pixels);
    g.getBufferSubData(g.PIXEL_PACK_BUFFER, 0, out, 8);
    g.bindBuffer(g.PIXEL_PACK_BUFFER, null);
    g.deleteBuffer(pixels);
    return out;
  };
  const send = async (frame: VideoFrame, field: number) => {
    const s = ws, last = before;
    let sent = () => {};
    before = new Promise((r) => (sent = r));
    try {
      if (!wanted || s?.readyState !== WebSocket.OPEN) return frame.close();
      const out = await read(frame, field);
      await last;
      if (s.readyState === WebSocket.OPEN) s.send(out);
      sent();
      // 送り残しが溜まっていたら、はけるまで次を受け取らない
      while (s.readyState === WebSocket.OPEN && s.bufferedAmount > out.length) await new Promise((r) => setTimeout(r, 2));
    } finally {
      sent();
      self.postMessage("done");
    }
  };
  self.onmessage = ({ data }) => {
    if (data.open) {
      wanted = data;
      connect();
    } else if (data.close) {
      wanted = null;
      ws?.close();
    } else void send(data.frame, data.field);
  };
}

export class Output {
  private worker: Worker | null = null;
  private on = false;
  private ready = false;
  private flying = 0;
  private due = 0;

  /** 送るか。はじめて送るときに Worker を作る */
  want(on: boolean): void {
    if (this.on === on) return;
    this.on = on;
    if (!on) return this.worker?.postMessage({ close: true });
    if (!this.worker) {
      const code = URL.createObjectURL(new Blob([`(${sender})(${JSON.stringify(PACK)})`], { type: "text/javascript" }));
      this.worker = new Worker(code);
      this.worker.onmessage = ({ data }: MessageEvent<boolean | "done">) => {
        if (data === "done") this.flying--;
        else this.ready = data;
      };
    }
    this.worker.postMessage({ open: `ws://${location.host}/ws/out`, most: MOST, retry: RETRY });
  }

  /** まだ次の絵の番でないか。送っているあいだは、送らないコマを描かずに GPU を空ける */
  early(now: number): boolean {
    // 番の少し手前なら、次のコマを待たずに描く
    if (!this.on || now >= this.due - 3) {
      this.due = Math.max(this.due + EVERY, now - EVERY);
      return false;
    }
    return true;
  }

  /** 描き終えた直後に呼ぶ。`field` は、映しているフィールドの番号 */
  capture(canvas: HTMLCanvasElement, now: number, field: number): void {
    if (!this.on || !this.ready || this.flying >= FLYING) return;
    this.flying++;
    const frame = new VideoFrame(canvas, { timestamp: now * 1000, alpha: "discard" });
    this.worker!.postMessage({ frame, field }, [frame]);
  }
}
