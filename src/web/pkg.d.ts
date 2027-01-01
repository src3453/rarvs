// wasm のビルド (npm run wasm) をしていなくても型の検査が通るようにする
declare module "*/pkg/rarvs_web.js" {
  export class WebEngine {
    invoke(cmd: string, args: string): string;
    invoke_bytes(cmd: string, args: string): Uint8Array;
    step(): boolean;
    delayed(): boolean;
    frame(): Uint8Array;
    period_ms(): number;
    picture_size(width: number, height: number): Uint32Array;
    push_picture(rgba: Uint8Array, width: number, height: number): void;
    open_camera(name: string): void;
    camera_ended(): void;
    open_video(name: string): void;
    set_playback(mode: string, position: number, duration: number): void;
    set_audio_levels(left: number, right: number): void;
  }
  export class WebSound {
    constructor(args: string, sampleRate: number);
    process(samples: Float32Array): Float32Array;
    finish(): Float32Array;
    levels(field: number): Float32Array;
  }
  export default function init(): Promise<unknown>;
}
