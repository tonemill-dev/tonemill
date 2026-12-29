/// Shows what the melody moves while it plays: the bend, the pressure and the timbre of each note that is
/// held, and the pedal. What a sound does by itself is not here.

import type { Moves } from "./messages.ts";

/// The widest bend, in semitones to each side.
const WIDEST = 12;

/// Where a bend stands, from 0 to 1, with none in the middle. Small ones are the most usual, so they
/// get the most room.
export function placed(bend: number): number {
  return 0.5 + (Math.sign(bend) * Math.sqrt(Math.min(1, Math.abs(bend) / WIDEST))) / 2;
}

/// Where the marks stand in each row, in the order of the page. A row that the melody does not use has none.
export function marks({ held, pedal }: Moves, uses: boolean[]): number[][] {
  const rows = [held.map((note) => placed(note[1])), held.map((note) => note[2]), held.map((note) => note[3]), [pedal]];
  return rows.map((row, index) => (uses[index] ? row : []));
}

export class Indicators {
  readonly #rows: HTMLElement[];
  #uses: boolean[] = [];

  /// The rows are on the page from the beginning, so that nothing moves when they are needed.
  constructor(list: HTMLElement) {
    this.#rows = [...list.children] as HTMLElement[];
  }

  /// What the chosen melody moves. This is all that a screen reader is told, as the rest changes all the time.
  use(uses: boolean[]) {
    this.#uses = uses;
    for (const [index, row] of this.#rows.entries()) {
      const isUsed = uses[index] ?? false;
      row.classList.toggle("idle", !isUsed);
      const words = isUsed ? "moves in this melody" : "not in this melody";
      const place = row.querySelector(".unseen") as HTMLElement;
      if (place.textContent !== words) place.textContent = words;
    }
  }

  draw(moves: Moves) {
    for (const [index, places] of marks(moves, this.#uses).entries()) {
      const track = this.#rows[index]?.querySelector(".track") as HTMLElement;
      while (track.childElementCount > places.length) track.lastElementChild?.remove();
      while (track.childElementCount < places.length) track.append(document.createElement("i"));
      for (const [note, place] of places.entries()) {
        (track.children[note] as HTMLElement).style.setProperty("--at", place.toFixed(3));
      }
    }
  }
}
