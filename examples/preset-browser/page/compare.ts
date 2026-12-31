/// Compares the sound with its effect to the sound without it.

import type { State } from "./messages.ts";
import { part } from "./parts.ts";

/// How often the difference in loudness is written, in milliseconds.
const OFTEN = 500;
/// The engine tells no larger difference, in decibels, and makes nothing equal beyond it.
const MOST = 40;

/// What the difference means, for people.
export function told(louder: number | null, isEqual: boolean, isPlaying: boolean): string {
  if (louder === null) return isPlaying ? "Listening to how loud it is." : "Play it to see how loud it is.";
  const amount = Math.abs(louder).toFixed(1);
  if (louder <= -MOST) return "With the effect, almost nothing is left.";
  if (amount === "0.0") return "As loud with the effect as without it.";
  const difference = `With the effect: ${amount} dB ${louder > 0 ? "louder" : "quieter"}.`;
  return isEqual && louder < MOST ? `${difference} This is evened out.` : difference;
}

export class Compare {
  readonly #part = part("compare");
  readonly #sides = [...this.#part.querySelectorAll<HTMLInputElement>("input[name=with]")];
  readonly #equal = part<HTMLInputElement>("equal");
  #state: State | undefined;
  #written = 0;

  constructor(change: (command: string) => void) {
    for (const side of this.#sides) side.addEventListener("change", () => change(`with ${side.value}`));
    this.#equal.addEventListener("change", () => change(`equal ${this.#equal.checked ? "on" : "off"}`));
  }

  show(state: State) {
    this.#state = state;
    const hasEffect = state.effect !== null;
    for (const side of this.#sides) side.checked = hasEffect && (side.value === "on") === state.isWith;
    this.#equal.checked = state.isEqual;
    for (const input of [...this.#sides, this.#equal]) input.disabled = !hasEffect;
    this.#part.classList.toggle("idle", !hasEffect);
    this.#written = 0;
  }

  /// Writes the difference, if it is time for that.
  tell(louder: number | null, isPlaying: boolean, time: number) {
    if (time - this.#written < OFTEN) return;
    this.#written = time;
    const text = this.#state?.effect ? told(louder, this.#state.isEqual, isPlaying) : "There is no effect to compare.";
    const line = part("louder");
    if (line.textContent !== text) line.textContent = text;
  }
}
