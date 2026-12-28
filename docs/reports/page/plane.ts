/// The poles and zeros of a filter in the plane beside its curves, with the circle on which all
/// frequencies lie.

import { button, element } from "./controls.ts";
import type { Curve } from "./data.ts";
import { step, written } from "./scale.ts";
import { drawn } from "./svg.ts";

/// Half of what is seen in each direction, when all of the circle is.
const WHOLE = 1.3;
/// What is smaller is only rounded: in the places of the points, whose circle has a radius of 1.
const ROUNDED = 1e-6;
/// The size of the drawing in its own units. They are pixels where it is as wide as its column.
const SIZE = 260;

/// A pole or a zero by its distance from 1, to the right and upwards.
type Point = [right: number, up: number];

export class Plane {
  readonly part: HTMLElement;
  readonly #drawing = element("div", { class: "plane" });
  readonly #list = element("ul", { class: "points" });
  readonly #scale = element("p", { class: "note" });
  readonly #closer = button("Closer to 0 Hz", () => {
    this.#isClose = !this.#isClose;
    this.#draw();
  });
  #isClose = false;
  #poles: Point[] = [];
  #zeros: Point[] = [];
  #rate = 48_000;
  #hertz = 0;

  constructor() {
    this.#closer.setAttribute("aria-pressed", "false");
    this.part = element("div", { class: "beside" },
      element("p", { class: "axis" }, "Poles and zeros"), this.#drawing, this.#list, this.#closer, this.#scale);
  }

  show(curves: Curve[], rate: number) {
    const points = (place: Curve["place"]) =>
      curves.filter((curve) => curve.place === place)
        .flatMap(({ x, y }) => x.map((right, index): Point => [right, y[index] ?? 0]));
    this.#poles = points("poles");
    this.#zeros = points("zeros");
    this.#rate = rate;
    this.#describe();
    this.#draw();
  }

  /// Marks the frequency under the cursor.
  point(hertz: number) {
    this.#hertz = hertz;
    this.#draw();
  }

  /// Half of what is seen around 1 from close by. It grows in steps, so that it stays the same while a
  /// control moves a little.
  get #close(): number {
    const farthest = Math.max(0, ...[...this.#poles, ...this.#zeros].map(([right, up]) => Math.hypot(right, up)));
    return farthest === 0 ? WHOLE : step(1.1 * farthest);
  }

  #describe() {
    const isEmpty = this.#poles.length + this.#zeros.length === 0;
    const entries = [
      ...this.#listed("Pole", this.#poles, pole),
      ...this.#listed("Zero", this.#zeros, zero),
      ...(isEmpty ? [element("li", {}, "No poles and no zeros: the sound passes as it is.")] : []),
    ];
    this.#list.replaceChildren(...entries);
  }

  /// Two that mirror each other are one entry, and so are two at the same place.
  #listed(name: string, points: Point[], sign: (x: number, y: number) => SVGElement[]) {
    const counts = new Map<string, number>();
    for (const [right, up] of points) {
      const inward = 1 - Math.hypot(1 + right, up);
      const turns = Math.abs(Math.atan2(up, 1 + right)) / (2 * Math.PI);
      const hertz = turns < ROUNDED ? 0 : turns * this.#rate;
      const text = `at ${written(hertz, { unit: "Hz", isLogarithmic: true }, [0, 1])}, ${distance(inward)}`;
      counts.set(text, (counts.get(text) ?? 0) + 1);
    }
    return [...counts].map(([text, count]) =>
      element("li", {},
        drawn("svg", { width: 14, height: 14, "aria-hidden": "true" }, ...sign(7, 7)),
        element("span", {}, `${count === 1 ? name : count === 2 ? `Two ${name.toLowerCase()}s` : `${count} ${name.toLowerCase()}s`} ${text}`)));
  }

  #draw() {
    const close = this.#close;
    const canGoCloser = close < 0.9;
    this.#closer.disabled = !canGoCloser;
    const isClose = this.#isClose && canGoCloser;
    this.#closer.setAttribute("aria-pressed", String(isClose));
    // From close by, 1 is in the middle, and otherwise 0 is.
    const half = isClose ? close : WHOLE;
    const middle = isClose ? 0 : -1;
    const x = (right: number) => (SIZE / 2) * (1 + (right - middle) / half);
    const y = (up: number) => (SIZE / 2) * (1 - up / half);
    const isSeen = ([right, up]: Point) => Math.abs(right - middle) <= half && Math.abs(up) <= half;

    // 1 - cos(a) is written so that small angles keep their digits.
    const onCircle = (angle: number): Point => [-2 * Math.sin(angle / 2) ** 2, Math.sin(angle)];
    const widest = isClose ? Math.min(Math.PI, 1.6 * half) : Math.PI;
    const circle = Array.from({ length: 121 }, (_, index) => {
      const [right, up] = onCircle(widest * (index / 60 - 1));
      return `${x(right).toFixed(2)} ${y(up).toFixed(2)}`;
    });
    const label = (text: string, right: number, up: number, anchor: string) =>
      drawn("text", { x: x(right), y: y(up), "text-anchor": anchor }, text);
    const cursor = onCircle((2 * Math.PI * this.#hertz) / this.#rate);
    const marks = [
      ...this.#zeros.filter(isSeen).flatMap(([right, up]) => zero(x(right), y(up))),
      ...this.#poles.filter(isSeen).flatMap(([right, up]) => pole(x(right), y(up))),
    ];
    this.#drawing.replaceChildren(drawn("svg", {
      viewBox: `0 0 ${SIZE} ${SIZE}`, role: "img",
      "aria-label": `Plane of poles and zeros with the unit circle${isClose ? ", close to 0 Hz" : ""}. The list has their places.`,
    },
      drawn("rect", { class: "ground", width: SIZE, height: SIZE }),
      drawn("path", { class: "ruling", d: `M0 ${y(0)}H${SIZE}M${x(isClose ? 0 : -1)} 0V${SIZE}` }),
      drawn("path", { class: "circle", d: `M${circle.join("L")}` }),
      label("0 Hz", isClose ? 0.05 * half : -0.08, 0.05 * half, isClose ? "start" : "end"),
      ...(isClose ? [] : [label("Nyquist", -1.92, 0.05 * half, "start")]),
      ...(this.#hertz > 0 && isSeen(cursor) ? [drawn("circle", { class: "here", cx: x(cursor[0]), cy: y(cursor[1]), r: 4 })] : []),
      ...marks,
    ));
    this.#scale.textContent = isClose
      ? `The square is ${Number((2 * half).toPrecision(2))} wide. The circle has a radius of 1.`
      : "The circle has a radius of 1. The dot on it is the frequency under the cursor.";
  }
}

function pole(x: number, y: number) {
  return [drawn("path", { class: "point", d: `M${x - 4.5} ${y - 4.5}l9 9m0 -9l-9 9` })];
}

function zero(x: number, y: number) {
  return [drawn("circle", { class: "point", cx: x, cy: y, r: 5 })];
}

/// How far a point lies within the circle, or outside of it.
function distance(inward: number): string {
  if (Math.abs(inward) < ROUNDED) return "on the circle";
  return `${Number(Math.abs(inward).toPrecision(2))} ${inward > 0 ? "within" : "outside of"} the circle`;
}
