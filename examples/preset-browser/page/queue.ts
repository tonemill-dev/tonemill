/// The sound that waits for its time, where the output takes it.

import type { Sound } from "./messages.ts";

/// Whatever happens in an instrument, the output gets numbers within full scale.
export function bounded(sound: Float32Array<ArrayBuffer>): Float32Array<ArrayBuffer> {
  return sound.map((sample) => Math.max(-1, Math.min(1, sample)) || 0);
}

export class Queue {
  #pieces: Sound[] = [];
  /// How much of the first piece is gone.
  #start = 0;
  /// How many frames were taken since the beginning.
  taken = 0;

  push(...pieces: Sound[]) {
    this.#pieces.push(...pieces);
  }

  /// Fills the two channels, and says how many frames were missing. In their place is silence.
  take(left: Float32Array, right: Float32Array): number {
    let filled = 0;
    while (filled < left.length) {
      const [piece] = this.#pieces;
      if (!piece) break;
      const count = Math.min(left.length - filled, piece[0].length - this.#start);
      left.set(piece[0].subarray(this.#start, this.#start + count), filled);
      right.set(piece[1].subarray(this.#start, this.#start + count), filled);
      filled += count;
      this.#start += count;
      if (this.#start === piece[0].length) {
        this.#pieces.shift();
        this.#start = 0;
      }
    }
    this.taken += filled;
    left.fill(0, filled);
    right.fill(0, filled);
    return left.length - filled;
  }
}
