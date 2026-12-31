/// Draws the waveform on ruled paper.

import { CYCLES, SPAN, type Shown } from "./scope.ts";
import type { Picture } from "./player.ts";

const SVG = "http://www.w3.org/2000/svg";
/// The size of the drawing in units of its own. The page stretches it.
const WIDTH = 600;
const HEIGHT = 240;
const MIDDLE = HEIGHT / 2;
/// How many points the line has.
const POINTS = 900;
/// How long a picture stays for those who asked for less movement, in milliseconds.
const CALM = 250;

function line(name: string, x1: number, y1: number, x2: number, y2: number) {
  const made = document.createElementNS(SVG, "line");
  made.setAttribute("class", name);
  for (const [key, value] of Object.entries({ x1, y1, x2, y2 })) made.setAttribute(key, String(value));
  return made;
}

export class Drawing {
  readonly #svg: SVGSVGElement;
  readonly #trace = document.createElementNS(SVG, "polyline");
  readonly #full: HTMLElement;
  readonly #span: HTMLElement;
  readonly #isCalm = matchMedia("(prefers-reduced-motion: reduce)");
  #shown: Shown | undefined;
  #last = 0;

  constructor(svg: SVGSVGElement, full: HTMLElement, span: HTMLElement) {
    this.#svg = svg;
    this.#full = full;
    this.#span = span;
    this.#trace.setAttribute("class", "trace");
  }

  /// Rules the paper: a strong line for each cycle, or for each 10 ms of what has none.
  rule(shown: Shown) {
    if (shown === this.#shown) return;
    this.#shown = shown;
    const parts = shown === "cycles" ? CYCLES : 5;
    const faint = shown === "cycles" ? 4 : 2;
    const lines = Array.from({ length: parts * faint + 1 }, (_, index) => {
      const x = (WIDTH * index) / (parts * faint);
      return line(index % faint === 0 ? "strong" : "faint", x, 0, x, HEIGHT);
    });
    for (const share of [0.25, 0.75]) lines.push(line("faint", 0, HEIGHT * share, WIDTH, HEIGHT * share));
    lines.push(line("zero", 0, MIDDLE, WIDTH, MIDDLE));
    this.#svg.replaceChildren(...lines, this.#trace);
    this.#span.textContent = {
      cycles: `${CYCLES} cycles of the lowest note`,
      strikes: `The first ${1000 * SPAN} ms of each stroke`,
      time: `${1000 * SPAN} ms at a time`,
    }[shown];
    this.#trace.setAttribute("points", `0,${MIDDLE} ${WIDTH},${MIDDLE}`);
  }

  /// Asks for a picture and draws it, if it is time for another one.
  draw(time: number, take: (count: number) => Picture | undefined) {
    if (this.#isCalm.matches && time - this.#last < CALM) return;
    this.#last = time;
    const picture = take(POINTS);
    if (!picture) return;
    const { points, full } = picture;
    const place = (value: number, index: number) => {
      const x = (WIDTH * index) / (POINTS - 1);
      const y = MIDDLE - (MIDDLE * 0.94 * value) / full;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    };
    this.#trace.setAttribute("points", Array.from(points, place).join(" "));
    const level = Math.round(20 * Math.log10(full));
    const words = `Edges at ${level === 0 ? "" : "−"}${-level || 0} dB`;
    if (this.#full.textContent !== words) this.#full.textContent = words;
  }
}
