/// The drawing of a graph: lines on ruled paper, with a cursor and a view that can be zoomed.

import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import type { Axis, Curve, Ink } from "./data.ts";
import { type Range, firstView, mark, rulings, share, valueAt } from "./scale.ts";

const LABEL_FONT = '"B612", "Verdana", sans-serif';

/// The name of the property that holds the color of a line.
export function colorOf(ink: Ink): string {
  switch (ink[0]) {
    case "model":
      return "--ink";
    case "part":
      return "--part";
    case "kind":
      return `--kind-${ink[1]}`;
    case "rank": {
      // Six steps from faint to strong. Fewer lines are spread over all of them.
      const [, rank, ranks] = ink;
      return `--rank-${ranks === 1 ? 5 : Math.round((5 * rank) / (ranks - 1))}`;
    }
    case "side":
      return ink[1] < 0 ? `--below-${-ink[1]}` : ink[1] > 0 ? `--above-${ink[1]}` : "--even";
  }
}

export class Plot {
  /// Called when the cursor moves, or when what lies under it changes.
  onCursor: () => void = () => {};
  onView: () => void = () => {};

  readonly #place: HTMLElement;
  readonly #graph: { x: Axis; y: Axis };
  /// Whether it has numbers along the axis below it. Of two graphs that share it, the lower one has.
  readonly #hasNumbers: boolean;
  /// Its height for each pixel of its width.
  readonly #shape: number;
  #curves: Curve[] = [];
  /// All lines that share the axis along them, also those of another graph.
  #all: Curve[] = [];
  #plot: uPlot | undefined;
  #view: { x: Range; y: Range } = { x: [0, 1], y: [0, 1] };
  /// Where the cursor is along the axis, from 0 to 1.
  #cursor = 0.5;
  #hidden = new Set<string>();

  constructor(place: HTMLElement, graph: { x: Axis; y: Axis }, shape: number, hasNumbers: boolean) {
    this.#place = place;
    this.#graph = graph;
    this.#shape = shape;
    this.#hasNumbers = hasNumbers;
    new ResizeObserver(() => this.#resize()).observe(place);
    matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => this.#build());
    place.addEventListener("pointerdown", (event) => this.#touch(event));
    place.addEventListener("pointermove", (event) => this.#touch(event));
  }

  get curves(): Curve[] {
    return this.#curves;
  }

  get view(): { x: Range; y: Range } {
    return this.#view;
  }

  get #whole() {
    return firstView(this.#graph.x, this.#graph.y, this.#curves, this.#all);
  }

  get isZoomed(): boolean {
    const { x, y } = this.#whole;
    return `${x} ${y}` !== `${this.#view.x} ${this.#view.y}`;
  }

  /// Lines that go together are drawn with the model on top, whose dashes let the others through.
  show(curves: Curve[], all: Curve[]) {
    const wasZoomed = this.#curves.length > 0 && this.isZoomed;
    this.#all = all;
    this.#curves = [...curves].sort((a, b) => Number(a.ink[0] === "model") - Number(b.ink[0] === "model"));
    if (!wasZoomed) this.#view = this.#whole;
    this.#build();
  }

  hide(name: string, isHidden: boolean) {
    if (isHidden) this.#hidden.add(name);
    else this.#hidden.delete(name);
    this.#plot?.batch(() => {
      for (const [index, curve] of this.#curves.entries()) {
        this.#plot?.setSeries(index + 1, { show: !this.#hidden.has(curve.name) });
      }
    });
  }

  /// Lets one name stand out from the others, or none.
  point(name: string | undefined) {
    const index = this.#curves.findIndex((curve) => curve.name === name);
    this.#plot?.setSeries(index < 0 ? null : index + 1, { focus: true });
  }

  moveCursor(to: number) {
    this.#cursor = Math.max(0, Math.min(1, to));
    this.#placeCursor();
  }

  get cursor(): number {
    return this.#cursor;
  }

  /// Does along the axis what another graph that shares it has done, without telling anybody.
  follow({ cursor, view }: Plot) {
    this.#cursor = cursor;
    if (`${view.x}` !== `${this.#view.x}`) {
      this.#view = { x: view.x, y: this.#view.y };
      this.#plot?.setScale("x", { min: view.x[0], max: view.x[1] });
    }
    this.#placeCursor(false);
  }

  /// The place closest to the cursor at which a line has a value. Between two places, a thin peak
  /// would read as something it is not.
  get at(): number {
    const index = this.#plot?.cursor.idx;
    const place = index == null ? undefined : this.#plot?.data[0][index];
    return place ?? valueAt(this.#cursor, this.#view.x, this.#graph.x.isLogarithmic);
  }

  /// Makes the view smaller around the cursor, or larger again.
  zoom(factor: number) {
    const { x } = this.#graph;
    const whole = this.#whole;
    const part = (at: number) => valueAt(at, this.#view.x, x.isLogarithmic);
    const low = this.#cursor - this.#cursor * factor;
    const high = low + factor;
    const across: Range = [Math.max(whole.x[0], part(low)), Math.min(whole.x[1], part(high))];
    const isWhole = across[0] <= whole.x[0] * (1 + 1e-9) && across[1] >= whole.x[1] * (1 - 1e-9);
    this.#look(isWhole ? whole : { x: across, y: this.#view.y });
  }

  showAll() {
    this.#look(this.#whole);
  }

  isFrom(low: number): boolean {
    return `${this.#view.x}` === `${[low, this.#whole.x[1]]}`;
  }

  /// Shows everything from a place on to the end.
  showFrom(low: number) {
    const { x, y } = this.#whole;
    this.#look({ x: [Math.max(low, x[0]), x[1]], y });
  }

  #look(view: { x: Range; y: Range }) {
    this.#view = view;
    this.#plot?.batch(() => {
      this.#plot?.setScale("x", { min: view.x[0], max: view.x[1] });
      this.#plot?.setScale("y", { min: view.y[0], max: view.y[1] });
    });
    this.#placeCursor();
    this.onView();
  }

  #placeCursor(tells = true) {
    const plot = this.#plot;
    if (!plot) return;
    plot.setCursor({ left: this.#cursor * plot.over.clientWidth, top: 0.5 * plot.over.clientHeight }, false);
    if (tells) this.onCursor();
  }

  /// A finger moves the cursor. Up and down still scrolls the page.
  #touch(event: PointerEvent) {
    if (event.pointerType === "mouse" || !this.#plot) return;
    const { left, width } = this.#plot.over.getBoundingClientRect();
    this.moveCursor((event.clientX - left) / width);
  }

  #size() {
    const width = this.#place.clientWidth;
    return { width, height: Math.round(this.#shape * Math.max(480, Math.min(768, width))) };
  }

  #resize() {
    const { width, height } = this.#size();
    if (!this.#plot || width === 0 || (width === this.#plot.width && height === this.#plot.height)) return;
    this.#plot.setSize({ width, height });
    this.#placeCursor();
  }

  #rule(plot: uPlot) {
    const { ctx, bbox } = plot;
    const read = (name: string) => getComputedStyle(this.#place).getPropertyValue(`--${name}`).trim();
    const line = (axis: "x" | "y", value: number) => {
      const part = share(value, this.#view[axis], this.#graph[axis].isLogarithmic);
      if (axis === "x") {
        const at = Math.round(bbox.left + part * bbox.width) + 0.5;
        ctx.moveTo(at, bbox.top);
        ctx.lineTo(at, bbox.top + bbox.height);
      } else {
        const at = Math.round(bbox.top + (1 - part) * bbox.height) + 0.5;
        ctx.moveTo(bbox.left, at);
        ctx.lineTo(bbox.left + bbox.width, at);
      }
    };
    ctx.save();
    ctx.setLineDash([]);
    ctx.fillStyle = read("paper");
    ctx.fillRect(bbox.left, bbox.top, bbox.width, bbox.height);
    ctx.lineWidth = Math.max(1, Math.round(devicePixelRatio / 2));
    const all = (["x", "y"] as const).map((axis) => ({ axis, ...this.#rulings(axis) }));
    for (const strength of ["faint", "strong"] as const) {
      ctx.beginPath();
      for (const rulings of all) {
        for (const value of rulings[strength]) line(rulings.axis, value);
      }
      ctx.strokeStyle = read(`${strength}-ruling`);
      ctx.stroke();
    }
    // Where nothing is raised or lowered.
    if (!this.#graph.y.isLogarithmic && this.#view.y[0] < 0 && this.#view.y[1] > 0) {
      ctx.beginPath();
      line("y", 0);
      ctx.strokeStyle = read("zero");
      ctx.stroke();
    }
    ctx.restore();
  }

  #rulings(axis: "x" | "y") {
    const { width, height } = this.#size();
    const most = axis === "x" ? Math.max(4, width / 85) : Math.max(4, height / 45);
    return rulings(this.#view[axis], this.#graph[axis].isLogarithmic, most);
  }

  /// Strong rulings, without those whose number would touch the one before.
  #labelled(plot: uPlot, axis: "x" | "y"): number[] {
    const { strong } = this.#rulings(axis);
    if (axis === "y" || !this.#graph.x.isLogarithmic) return strong;
    const width = plot.over.clientWidth || this.#size().width;
    let last = -Infinity;
    return strong.filter((value) => {
      const at = share(value, this.#view.x, true) * width;
      if (at - last < 34) return false;
      last = at;
      return true;
    });
  }

  #build() {
    if (this.#curves.length === 0) return;
    const read = (name: string) => getComputedStyle(this.#place).getPropertyValue(`--${name}`).trim();
    const scale = (axis: "x" | "y"): uPlot.Scale => ({
      time: false,
      distr: this.#graph[axis].isLogarithmic ? 3 : 1,
      range: () => this.#view[axis],
    });
    const axis = (name: "x" | "y"): uPlot.Axis => ({
      scale: name,
      stroke: read("quiet-ink"),
      font: `12px ${LABEL_FONT}`,
      size: name === "y" ? 50 : this.#hasNumbers ? 30 : 8,
      gap: 6,
      grid: { show: false },
      ticks: { show: false },
      border: { show: false },
      splits: (plot) => this.#labelled(plot, name),
      filter: (_, values) => values,
      values: (_, values) =>
        values.map((value) => (name === "x" && !this.#hasNumbers ? "" : mark(value, this.#graph[name].unit))),
    });
    const options: uPlot.Options = {
      ...this.#size(),
      padding: [8, 14, 0, 0],
      legend: { show: false },
      scales: { x: scale("x"), y: scale("y") },
      axes: [axis("x"), axis("y")],
      focus: { alpha: 0.2 },
      cursor: {
        y: false,
        drag: { x: true, y: true, uni: 24, setScale: false },
        points: { size: 7 },
        // Every line has places of its own, so the point is put on the nearest one of each.
        dataIdx: (plot, series, index) => nearest(plot.data[series], index),
        bind: {
          dblclick: () => () => {
            this.showAll();
            return null;
          },
        },
      },
      series: [
        {},
        ...this.#curves.map((curve): uPlot.Series => {
          const isModel = curve.ink[0] === "model";
          return {
            label: curve.name,
            show: !this.#hidden.has(curve.name),
            stroke: getComputedStyle(this.#place).getPropertyValue(colorOf(curve.ink)).trim(),
            width: isModel || curve.ink[0] === "part" ? 1.25 : 2,
            ...(isModel ? { dash: [5, 5] } : {}),
            points: curve.x.length <= 40 && !isModel ? { show: true, size: 5 } : {},
          };
        }),
      ],
      hooks: {
        drawClear: [(plot) => this.#rule(plot)],
        // The place of the cursor depends on the size, which is known once it is drawn.
        draw: [() => this.#placeCursor()],
        setCursor: [
          (plot) => {
            const { left, event } = plot.cursor;
            // Only the mouse moves it here, and outside of the graph it stays where it was.
            if (!event || left === undefined || left < 0) return;
            this.#cursor = left / plot.over.clientWidth;
            this.onCursor();
          },
        ],
        setSelect: [(plot) => this.#select(plot)],
      },
    };
    const data = uPlot.join(this.#curves.map((curve) => [curve.x, curve.y] as uPlot.AlignedData));
    this.#plot?.destroy();
    this.#plot = new uPlot(options, data, this.#place);
    this.#placeCursor();
  }

  /// Zooms into what was drawn with the mouse.
  #select(plot: uPlot) {
    const { left, top, width, height } = plot.select;
    if (width < 4 && height < 4) return;
    const across = plot.over.clientWidth;
    const down = plot.over.clientHeight;
    const isWide = width >= 4 && width < across;
    const isHigh = height >= 4 && height < down;
    const part = (axis: "x" | "y", from: number, to: number): Range => {
      const { isLogarithmic } = this.#graph[axis];
      return [valueAt(from, this.#view[axis], isLogarithmic), valueAt(to, this.#view[axis], isLogarithmic)];
    };
    plot.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
    this.#look({
      x: isWide ? part("x", left / across, (left + width) / across) : this.#view.x,
      y: isHigh ? part("y", 1 - (top + height) / down, 1 - top / down) : this.#view.y,
    });
  }
}

/// The place closest to this one at which a line has a value.
function nearest(values: ArrayLike<number | null | undefined> | undefined, index: number): number {
  if (!values) return index;
  for (let distance = 0; distance < values.length; distance += 1) {
    if (values[index - distance] != null) return index - distance;
    if (values[index + distance] != null) return index + distance;
  }
  return index;
}
