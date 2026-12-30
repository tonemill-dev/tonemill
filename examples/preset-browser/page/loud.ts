/// Decides when the page says that the sound is held down. A single crest of noise or of a low note is
/// no reason, and what is said stays for long enough to be read.

/// So many pieces within this time are a reason, in seconds.
const REASON = { pieces: 5, within: 0.5 };
/// How long it is said after the last reason, in seconds.
const HOLD = 2;

export class Loud {
  readonly #rate: number;
  /// The pieces that are held down, by their first frame: those that are still to be heard, and the last
  /// ones before them.
  #pieces: number[] = [];
  #end = -Infinity;

  constructor(rate: number) {
    this.#rate = rate;
  }

  add(frame: number) {
    this.#pieces.push(frame);
  }

  /// Whether it is said when everything before a frame has been heard.
  isSaid(heard: number): boolean {
    const before = REASON.pieces - 1;
    while ((this.#pieces[before] ?? Infinity) <= heard) {
      const [first, last] = [this.#pieces[0] as number, this.#pieces[before] as number];
      if (last - first <= REASON.within * this.#rate) this.#end = last + HOLD * this.#rate;
      this.#pieces.shift();
    }
    return heard < this.#end;
  }
}
