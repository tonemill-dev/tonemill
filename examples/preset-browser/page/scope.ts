/// Finds the part of the sound that the picture shows, so that a steady note stands still.
///
/// The page knows which note is played, so it knows how long a cycle lasts, and moves from picture to
/// picture by whole cycles. What is left are the movements of the sound itself: vibrato, glides and
/// oscillators that are a little out of tune. For these, the picture follows the phase of the
/// fundamental. Tones without one, such as breath, stay with the cycles of the note.

import type { Moves, NoteEvent, Piece } from "./messages.ts";

/// How many cycles of the note the picture shows.
export const CYCLES = 3;
/// How much a picture shows of what has no cycle, in seconds.
export const SPAN = 0.05;
/// What it shows: cycles of the lowest note, the beginning of each strike of a kit, or for a sound without
/// notes one stretch of time after the other.
export type Shown = "cycles" | "strikes" | "time";

/// How long a note takes until its cycles can be told from those of the note before, in seconds.
const SETTLING = 0.15;

/// The last few seconds of the output, by the number of the frame.
export class Memory {
  readonly #samples: Float32Array;
  /// One after the last frame.
  end = 0;

  constructor(length: number) {
    this.#samples = new Float32Array(length);
  }

  add({ frame, mono }: Pick<Piece, "frame" | "mono">) {
    for (const [index, sample] of mono.entries()) this.#samples[(frame + index) % this.#samples.length] = sample;
    this.end = frame + mono.length;
  }

  /// What was never there, or is gone, is silence.
  at(frame: number): number {
    const isThere = frame >= 0 && frame < this.end && frame >= this.end - this.#samples.length;
    return isThere ? (this.#samples[frame % this.#samples.length] as number) : 0;
  }
}

/// Where the picture begins and ends, in frames. Both can lie between two samples.
export interface View {
  start: number;
  length: number;
  /// How many cycles there are, or 0 for what has none.
  cycles: number;
}

/// How alike the sound is to itself some frames before, from -1 to 1.
function likeness(sound: Memory, end: number, lag: number, length: number): number {
  const whole = Math.floor(lag);
  const part = lag - whole;
  // A few hundred points say enough.
  const stride = Math.max(1, Math.floor(length / 400));
  let [both, one, other] = [0, 0, 0];
  for (let frame = Math.floor(end - length); frame < end - 1; frame += stride) {
    const now = sound.at(frame);
    const before = (1 - part) * sound.at(frame - whole) + part * sound.at(frame - whole - 1);
    both += now * before;
    one += now * now;
    other += before * before;
  }
  return one > 0 && other > 0 ? both / Math.sqrt(one * other) : 0;
}

/// The phase of one frequency at a frame, in cycles, and its share of the sound from 0 to 1.
function phase(sound: Memory, end: number, period: number, cycles: number, at: number) {
  const length = cycles * period;
  let [real, imaginary, power, weights] = [0, 0, 0, 0];
  for (let frame = Math.ceil(end - length); frame < end; frame += 1) {
    const sample = sound.at(frame);
    // This window hides all other harmonics exactly.
    const weight = 0.5 - 0.5 * Math.cos((2 * Math.PI * (frame - end + length)) / length);
    const angle = (2 * Math.PI * (frame - at)) / period;
    real += weight * sample * Math.cos(angle);
    imaginary -= weight * sample * Math.sin(angle);
    power += weight * sample * sample;
    weights += weight;
  }
  if (power === 0) return { phase: 0, share: 0 };
  return {
    phase: Math.atan2(imaginary, real) / (2 * Math.PI),
    share: Math.min(1, Math.sqrt((2 * (real * real + imaginary * imaginary)) / (weights * power))),
  };
}

/// Follows the notes, and gives the view for each picture.
export class Scope {
  readonly #sound: Memory;
  readonly #rate: number;
  #events: NoteEvent[] = [];
  /// The lowest note that is held, or was the last, and the one before it, as periods in frames.
  #period = 0;
  #former = 0;
  /// The periods of all notes that are held, or were the last, in the order in which they began.
  #chord: number[] = [];
  /// The one of them that is heard alone, from an instrument that plays one note at a time.
  #alone: number | undefined;
  /// What the melody does at the moment that is heard.
  moves: Moves = { held: [], pedal: 0 };
  /// The frame of the last strike.
  #strike = Number.NEGATIVE_INFINITY;
  /// Where a cycle begins.
  #anchor = 0;
  /// How many cycles of the note pass until the sound repeats. An oscillator an octave below makes two.
  #repeats = 1;
  /// The frame at which the present note began. For a moment after it, the sound is still that of the
  /// note before, and the picture may jump.
  #since = 0;

  constructor(sound: Memory, rate: number) {
    this.#sound = sound;
    this.#rate = rate;
  }

  add(events: NoteEvent[]) {
    this.#events.push(...events);
  }

  /// Takes what was heard before a frame. A hidden tab asks for no pictures, and would collect it for hours.
  pass(heard: number) {
    const next = this.#events.findIndex(({ frame }) => frame > heard);
    for (const event of this.#events.splice(0, next < 0 ? this.#events.length : next)) this.#take(event);
  }

  /// The view when everything before a frame has been heard. `undefined` before the first note, unless
  /// time is shown.
  view(heard: number, shown: Shown): View | undefined {
    this.pass(heard);
    const length = SPAN * this.#rate;
    if (shown === "strikes") {
      const start = this.#strike;
      return Number.isFinite(start) ? { start, length, cycles: 0 } : undefined;
    }
    // Each stretch stays until the next one is whole. Noise that runs through the picture would only flicker.
    if (shown === "time") return { start: (Math.floor(heard / length) - 1) * length, length, cycles: 0 };
    return this.#period > 0 ? this.#follow(heard) : undefined;
  }

  #take({ frame, held, pedal, isStrike }: NoteEvent) {
    this.moves = { held, pedal };
    if (isStrike) this.#strike = frame;
    // After the end of a note, its sound rings on.
    if (held.length === 0) return;
    this.#chord = held.map(([frequency]) => this.#rate / frequency);
    const period = Math.max(...this.#chord);
    if (period === this.#period) return;
    this.#former = this.#period;
    this.#period = period;
    this.#since = frame;
  }

  #follow(heard: number): View {
    const alone = this.#chord.length > 1 ? this.#heardAlone(heard) : undefined;
    if (alone !== this.#alone) this.#since = heard;
    this.#alone = alone;
    const isChord = this.#chord.length > 1 && alone === undefined;
    const period = alone ?? (isChord ? this.#period : this.#sounding(heard));
    const length = CYCLES * period;
    const isSettled = heard > this.#since + SETTLING * this.#rate;
    if (!isSettled) this.#anchor = heard - length;
    this.#repeats = isChord ? 1 : this.#repetition(heard, period);

    const step = this.#repeats * period;
    let start = this.#anchor + step * Math.floor((heard - length - this.#anchor) / step);
    // Notes of a chord lie close together, and it takes longer to tell them apart.
    const { phase: turned, share } = phase(this.#sound, heard, period, isChord ? 12 : 4, start);
    // A cycle begins where the fundamental rises through zero, a quarter of a cycle before its peak.
    let off = -turned - 0.25;
    // Two oscillators that are a little out of tune cancel the fundamental now and then, and it comes
    // back the other way up. The picture stays, and does not jump by half a cycle.
    off -= isSettled ? Math.round(2 * off) / 2 : Math.round(off);
    // While the fundamental is weak, its phase says little.
    const trust = isSettled ? Math.min(1, (share / 0.5) ** 2) : 1;
    start += trust * off * period;
    if (start > heard - length) start -= step;
    this.#anchor = start;
    return { start, length, cycles: CYCLES };
  }

  /// Looks for a note of a chord with which the whole sound repeats, first at the one found before.
  #heardAlone(heard: number): number | undefined {
    const alike = (period: number) =>
      Math.max(...[period, 2 * period].map((lag) => likeness(this.#sound, heard, lag, 3 * period)));
    if (this.#alone !== undefined && this.#chord.includes(this.#alone) && alike(this.#alone) > 0.8) return this.#alone;
    return this.#chord.findLast((period) => alike(period) > 0.95);
  }

  /// The period of the note, or of what is heard on the way there from the note before.
  #sounding(heard: number): number {
    const alike = (period: number) => likeness(this.#sound, heard, period, 2 * period);
    const [from, to] = [this.#former, this.#period];
    if (from === 0 || alike(to) > 0.8 || alike(2 * to) > 0.8) return to;
    let [best, most] = [to, 0.9];
    const STEPS = 24;
    for (let step = 0; step < STEPS; step += 1) {
      const period = to * (from / to) ** (step / STEPS);
      const found = alike(period);
      if (found > most) [best, most] = [period, found];
    }
    return best;
  }

  #repetition(heard: number, period: number): number {
    const alike = [1, 2, 3, 4].map((count) => likeness(this.#sound, heard, count * period, 2 * period));
    const best = Math.max(...alike);
    // It stays as it is while that is about as good.
    if ((alike[this.#repeats - 1] as number) > best - 0.05) return this.#repeats;
    return 1 + alike.findIndex((found) => found > best - 0.02);
  }
}

/// The height of the picture. It follows a sound that becomes louder at once, and one that becomes
/// softer only after a while, in steps, so that it does not jump about.
export class Height {
  /// The highest sample that still fits.
  full = 0.25;
  /// Since when the sound is soft, and its highest sample since then.
  #soft: { since: number; peak: number } | undefined;

  /// `peak` is the highest sample of the picture, `time` is in seconds.
  fit(peak: number, time: number): number {
    const LOWEST = 2 ** -8;
    while (peak > this.full && this.full < 1) this.full *= 2;
    if (peak > 0.45 * this.full) {
      this.#soft = undefined;
      return this.full;
    }
    this.#soft ??= { since: time, peak };
    this.#soft.peak = Math.max(this.#soft.peak, peak);
    // Silence is no reason to look closer.
    if (time - this.#soft.since > 2.5) {
      while (this.#soft.peak > LOWEST / 4 && this.#soft.peak < 0.45 * this.full && this.full > LOWEST) this.full /= 2;
      this.#soft = undefined;
    }
    return this.full;
  }
}

/// Values at even distances over a view, between the samples too. With a sharp edge, straight lines
/// from sample to sample would flicker, as the samples lie elsewhere in each cycle.
export function drawn(sound: Memory, { start, length }: View, count: number): Float32Array {
  const REACH = 8;
  const values = new Float32Array(count);
  for (let index = 0; index < count; index += 1) {
    const at = start + (length * index) / (count - 1);
    const middle = Math.floor(at);
    let value = 0;
    for (let frame = middle - REACH + 1; frame <= middle + REACH; frame += 1) {
      const x = at - frame;
      const weight = x === 0 ? 1 : (REACH * Math.sin(Math.PI * x) * Math.sin((Math.PI * x) / REACH)) / (Math.PI * x) ** 2;
      value += weight * sound.at(frame);
    }
    values[index] = value;
  }
  return values;
}
