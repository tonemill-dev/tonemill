/// The slider that shows where the melody is, and takes it somewhere else.

/// From this length on, in seconds, a step is a whole second, so that the arrow keys get somewhere.
const LONG = 100;

/// A time as people read it.
export function clock(seconds: number): string {
  const whole = Math.floor(seconds + 1e-6);
  const two = (number: number) => String(number).padStart(2, "0");
  const [hours, minutes] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60];
  return `${hours > 0 ? `${hours}:${two(minutes)}` : minutes}:${two(whole % 60)}`;
}

/// Where the melody is from one frame of the output on, in seconds. Between two melodies it is nowhere.
export interface Passed {
  frame: number;
  place: number | null;
}

export class Place {
  readonly #slider: HTMLInputElement;
  readonly #text: HTMLElement;
  #length = 0;
  /// The first frame that belongs to what the engine said last. Until it is heard, the slider would go
  /// back to where the melody was before a jump.
  #since = 0;
  /// Whether a hand moves the slider, or it waits for the engine to go there.
  #isMoved = false;
  #isAsked = false;

  constructor(slider: HTMLInputElement, text: HTMLElement, jump: (seconds: number) => void) {
    this.#slider = slider;
    this.#text = text;
    slider.addEventListener("input", () => {
      this.#isMoved = true;
      this.#say(true);
    });
    // With a mouse, this comes when it is let go.
    slider.addEventListener("change", () => {
      this.#isMoved = false;
      this.#isAsked = true;
      jump(slider.valueAsNumber);
    });
    // A hand that lets go where it began has changed nothing, so nothing else says that it is gone.
    for (const end of ["pointerup", "pointercancel"]) window.addEventListener(end, () => this.#isMoved = false);
    slider.addEventListener("focus", () => this.#say(true));
  }

  /// What the engine says, after everything that it was asked for. What has no length has no place either.
  show(length: number, place: number, since: number) {
    this.#isAsked = false;
    this.#since = since;
    if (this.#isMoved) return;
    this.#length = length;
    this.#slider.max = String(length);
    this.#slider.step = length < LONG ? "0.1" : "1";
    this.#set(place, true);
  }

  /// What is heard.
  follow(heard: Passed | undefined) {
    if (this.#isMoved || this.#isAsked || !heard || heard.frame < this.#since || heard.place === null) return;
    // A screen reader would read each second to whoever is on the slider.
    this.#set(heard.place, document.activeElement !== this.#slider);
  }

  #set(place: number, isRead: boolean) {
    this.#slider.value = String(place);
    this.#say(isRead);
  }

  #say(isRead: boolean) {
    const text = this.#length === 0 ? "" : `${clock(this.#slider.valueAsNumber)} of ${clock(this.#length)}`;
    if (this.#text.textContent !== text) this.#text.textContent = text;
    if (isRead && this.#slider.ariaValueText !== text) this.#slider.ariaValueText = text;
  }
}
