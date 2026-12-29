/// Hands the computed sound to the output, on the thread of the audio device.

import type { Taken } from "./messages.ts";
import { Queue } from "./queue.ts";

/// How often the others hear about it, in blocks of the device.
const BLOCKS = 4;

/// The part of the scope of a worklet that is used here. TypeScript does not know it.
declare const currentTime: number;
declare const sampleRate: number;
declare function registerProcessor(name: string, processor: unknown): void;
declare const AudioWorkletProcessor: new () => { port: MessagePort };

class Speaker extends AudioWorkletProcessor {
  #queue = new Queue();
  #missing = 0;
  #blocks = 0;
  #worker: MessagePort | undefined;

  constructor() {
    super();
    this.port.onmessage = ({ data }: MessageEvent<MessagePort>) => {
      this.#worker = data;
      data.onmessage = (event) => this.#queue.push(...event.data);
    };
  }

  process(_: unknown, [output]: Float32Array[][]) {
    const [left, right] = output ?? [];
    if (!left || !right) return true;
    this.#missing += this.#queue.take(left, right);
    this.#blocks += 1;
    if (this.#blocks % BLOCKS === 0) {
      const time = currentTime + left.length / sampleRate;
      const taken: Taken = { frames: this.#queue.taken, time, missing: this.#missing };
      this.#missing = 0;
      this.port.postMessage(taken);
      this.#worker?.postMessage(taken);
    }
    return true;
  }
}

registerProcessor("speaker", Speaker);
