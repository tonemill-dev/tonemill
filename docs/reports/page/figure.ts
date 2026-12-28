/// A graph with its controls, its legend and its values as text.

import type { ChoiceControl, Control, Curve, Graph, NumberControl, Values } from "./data.ts";
import { defaults } from "./data.ts";
import { Plot, color } from "./plot.ts";
import { share, valueAt, written } from "./scale.ts";

type Measure = (values: Values) => Promise<{ curves: Curve[]; note: string }>;

let count = 0;

function element<K extends keyof HTMLElementTagNameMap>(
  name: K,
  properties: Partial<Record<string, string | number | boolean>> = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const made = document.createElement(name);
  for (const [key, value] of Object.entries(properties)) {
    if (value === undefined || value === false) continue;
    made.setAttribute(key, value === true ? "" : String(value));
  }
  made.append(...children);
  return made;
}

/// Fills a `<figure>` that has only a caption.
export function fillFigure(place: HTMLElement, graph: Graph, measure: Measure) {
  count += 1;
  const id = `graph-${place.dataset.graph}`;
  place.id = id;
  const caption = place.querySelector("figcaption");
  if (!caption) throw new Error(`${id} has no caption`);
  caption.id = `${id}-caption`;
  const values = defaults(graph);
  const setters: (() => void)[] = [];

  const surface = element("div", { class: "surface" });
  const plot = new Plot(surface, graph);
  const cursor = element("div", {
    class: "plot",
    role: "slider",
    tabindex: 0,
    "aria-label": `Cursor on the axis ${graph.x.label.toLowerCase()}`,
    "aria-describedby": `${id}-caption ${id}-summary`,
    "aria-valuemin": 0,
    "aria-valuemax": 100,
    "aria-valuenow": 50,
  }, surface);
  const summary = element("p", { class: "unseen", id: `${id}-summary` });
  const legend = element("ul", { class: "legend" });
  const at = element("p", { class: "at" });
  const note = element("p", { class: "note" }, "Not computed yet");
  const table = element("details", { class: "values" }, element("summary", {}, "Values as a table"));

  const button = (text: string, action: () => void) => {
    const made = element("button", { type: "button" }, text);
    made.addEventListener("click", action);
    return made;
  };
  const back = button("Back to the settings of the text", () => {
    Object.assign(values, defaults(graph));
    for (const set of setters) set();
    update();
  });
  const all = button("Show all", () => plot.showAll());
  const closer = button("Zoom in", () => plot.zoom(0.5));
  const further = button("Zoom out", () => plot.zoom(2));

  const controls = element("div", { class: "controls" });
  for (const control of graph.controls) {
    const { part, set } = "choices" in control ? choice(id, control, change) : slider(id, control, change);
    const isIdle = () => {
      const [other, choices] = control.needs ?? [];
      return other !== undefined && values[other] !== undefined && !choices?.includes(String(values[other]));
    };
    setters.push(() => {
      set(values[control.name] as never);
      for (const input of part.querySelectorAll<HTMLInputElement>("input, select")) input.disabled = isIdle();
      part.classList.toggle("idle", isIdle());
    });
    controls.append(part);
  }

  function change(control: Control, value: string | number) {
    values[control.name] = value;
    for (const set of setters) set();
    update();
  }

  let latest = 0;
  async function update() {
    latest += 1;
    const mine = latest;
    const first = defaults(graph);
    back.disabled = Object.entries(first).every(([name, value]) => values[name] === value);
    place.dataset.state = "computing";
    try {
      const result = await measure({ ...values });
      if (mine !== latest) return;
      place.dataset.state = "ready";
      note.textContent = result.note;
      plot.show(result.curves);
      showLegend();
      describe();
      showCursor();
    } catch (error) {
      if (mine !== latest) return;
      place.dataset.state = "failed";
      const reason = error instanceof Error ? error.message : String(error);
      note.textContent = `This graph could not be computed. ${reason}`;
    }
  }

  /// Lines of the same name share a place in the legend.
  let names: { name: string; value: HTMLElement; curves: Curve[] }[] = [];
  const hidden = new Set<string>();
  function showLegend() {
    const byName = Map.groupBy(plot.curves, (curve) => curve.name);
    const isSame = names.length === byName.size && names.every(({ name }) => byName.has(name));
    if (isSame) {
      for (const entry of names) entry.curves = byName.get(entry.name) ?? [];
      return;
    }
    names = [];
    legend.replaceChildren();
    for (const [name, curves] of byName) {
      const ink = curves[0]?.ink ?? ["model"];
      const key = element("span", { class: `key ${ink[0]}`, "aria-hidden": "true" });
      const keyColor = () => key.style.setProperty("color", color(ink, place));
      keyColor();
      matchMedia("(prefers-color-scheme: dark)").addEventListener("change", keyColor);
      const value = element("span", { class: "value" });
      const entry = element("button", { type: "button", "aria-pressed": "true", title: "Show or hide this line" },
        key, element("span", { class: "name" }, name), value);
      entry.addEventListener("click", () => {
        const isHidden = !hidden.has(name);
        if (isHidden) hidden.add(name);
        else hidden.delete(name);
        entry.setAttribute("aria-pressed", String(!isHidden));
        plot.hide(name, isHidden);
      });
      entry.addEventListener("pointerenter", () => plot.point(name));
      entry.addEventListener("pointerleave", () => plot.point(undefined));
      entry.setAttribute("aria-pressed", String(!hidden.has(name)));
      plot.hide(name, hidden.has(name));
      names.push({ name, value, curves });
      legend.append(element("li", {}, entry));
    }
  }

  function showCursor() {
    const { x, y } = plot.view;
    const here = written(plot.at, graph.x, x);
    at.textContent = graph.x.unit === "" ? `${graph.x.label} ${here}` : here;
    const spoken: string[] = [];
    for (const { name, value, curves } of names) {
      // Several lines of one name have no single value.
      const found = curves.length === 1 ? valueNear(curves[0] as Curve, plot.at) : undefined;
      value.textContent = found === undefined ? "" : written(found, graph.y, y);
      if (found !== undefined && !hidden.has(name)) spoken.push(`${name} ${value.textContent}`);
    }
    cursor.setAttribute("aria-valuenow", String(Math.round(100 * plot.cursor)));
    cursor.setAttribute("aria-valuetext", `${at.textContent}: ${spoken.join(", ")}`);
  }

  function describe() {
    const { x, y } = plot.view;
    all.disabled = !plot.isZoomed;
    further.disabled = all.disabled;
    const lines = names.flatMap(({ name, curves }) => {
      const [curve] = curves;
      if (!curve || curves.length > 1) return [`${name} (${curves.length} lines)`];
      const numbers = curve.y.filter((value) => value !== null);
      const [low, high] = [Math.min(...numbers), Math.max(...numbers)];
      return [`${name}, from ${written(low, graph.y, y)} to ${written(high, graph.y, y)}`];
    });
    summary.textContent =
      `${graph.y.label} by ${graph.x.label.toLowerCase()}, seen from ${written(x[0], graph.x, x)} to ` +
      `${written(x[1], graph.x, x)}. ${lines.join(". ")}. Arrow keys move the cursor, plus and minus zoom, ` +
      "and 0 shows all.";
    if (table.open) fillTable();
  }

  function fillTable() {
    const { x, y } = plot.view;
    const single = names.filter(({ curves }) => curves.length === 1);
    const head = element("tr", {}, element("th", { scope: "col" }, graph.x.label),
      ...single.map(({ name }) => element("th", { scope: "col" }, name)));
    const rows = Array.from({ length: 25 }, (_, index) => {
      const place = valueAt(index / 24, x, graph.x.isLogarithmic);
      return element("tr", {}, element("th", { scope: "row" }, written(place, graph.x, x)),
        ...single.map(({ curves }) => {
          const value = valueNear(curves[0] as Curve, place);
          return element("td", {}, value === undefined ? "" : written(value, graph.y, y));
        }));
    });
    const made = element("div", { class: "scroll", tabindex: 0, role: "region", "aria-label": "Values as a table" },
      element("table", {}, element("thead", {}, head), element("tbody", {}, ...rows)));
    table.replaceChildren(table.firstElementChild as Element, made);
  }

  plot.onCursor = showCursor;
  plot.onView = () => {
    describe();
    showCursor();
  };
  table.addEventListener("toggle", () => {
    if (table.open) fillTable();
  });
  cursor.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const stride = event.shiftKey ? 0.1 : 0.01;
    const actions: Record<string, () => void> = {
      ArrowLeft: () => plot.moveCursor(plot.cursor - stride),
      ArrowDown: () => plot.moveCursor(plot.cursor - stride),
      ArrowRight: () => plot.moveCursor(plot.cursor + stride),
      ArrowUp: () => plot.moveCursor(plot.cursor + stride),
      PageDown: () => plot.moveCursor(plot.cursor - 0.1),
      PageUp: () => plot.moveCursor(plot.cursor + 0.1),
      Home: () => plot.moveCursor(0),
      End: () => plot.moveCursor(1),
      "+": () => plot.zoom(0.5),
      "=": () => plot.zoom(0.5),
      "-": () => plot.zoom(2),
      0: () => plot.showAll(),
    };
    const action = actions[event.key];
    if (!action) return;
    event.preventDefault();
    action();
  });

  const unit = ({ label, unit }: Graph["x"]) =>
    unit === "" ? label : `${label} in ${unit === "°" ? "degrees" : unit}`;
  const drawing = element("div", { class: "drawing" },
    element("p", { class: "axis" }, unit(graph.y)), cursor, element("p", { class: "axis across" }, unit(graph.x)));
  const buttons = element("div", { class: "buttons" }, closer, further, all, ...(graph.controls.length > 0 ? [back] : []));
  place.prepend(
    ...(graph.controls.length > 0 ? [controls] : []),
    element("div", { class: "graph" }, drawing, element("div", { class: "side" }, at, legend)),
    buttons, summary,
  );
  place.append(note, table);
  for (const set of setters) set();
  for (const button of [closer, further, all, back]) button.disabled = true;

  // Only what is close to being seen is computed.
  const seen = new IntersectionObserver((entries) => {
    if (!entries.some((entry) => entry.isIntersecting)) return;
    seen.disconnect();
    closer.disabled = false;
    update();
  }, { rootMargin: "800px" });
  seen.observe(place);
}

/// The value of a line at a place, if it reaches that far.
export function valueNear(curve: Curve, at: number): number | undefined {
  const { x, y } = curve;
  const after = x.findIndex((place) => place >= at);
  const last = x.at(-1) ?? 0;
  if (after < 0) return at <= last * 1.001 ? (y.at(-1) ?? undefined) : undefined;
  if (after === 0) return at >= (x[0] ?? 0) * 0.999 ? (y[0] ?? undefined) : undefined;
  const [low, high] = [x[after - 1] as number, x[after] as number];
  const [from, to] = [y[after - 1], y[after]];
  if (from == null || to == null) return undefined;
  return from + ((to - from) * (at - low)) / (high - low);
}

interface Part<T> {
  part: HTMLElement;
  set: (value: T) => void;
}

function choice(id: string, control: ChoiceControl, change: (control: Control, value: string) => void): Part<string> {
  const name = `${id}-${control.name}`;
  const select = element("select", { id: name },
    ...control.choices.map((choice) => element("option", { value: choice }, choice)));
  select.addEventListener("change", () => change(control, select.value));
  return {
    part: element("div", { class: "control" }, element("label", { for: name }, control.label), select),
    set: (value) => {
      select.value = value;
    },
  };
}

function slider(id: string, control: NumberControl, change: (control: Control, value: number) => void): Part<number> {
  const STEPS = 400;
  const name = `${id}-${control.name}`;
  const range: [number, number] = [control.low, control.high];
  const rounded = (value: number) => {
    const digits = control.isLogarithmic ? Number(value.toPrecision(value >= 100 ? 3 : 2)) : Math.round(10 * value) / 10;
    return Math.max(control.low, Math.min(control.high, digits));
  };
  const input = element("input", {
    id: name, type: "number", step: "any", min: control.low, max: control.high, inputmode: "decimal",
  });
  const slide = element("input", {
    type: "range", min: 0, max: STEPS, step: 1, "aria-label": `${control.label}, slider`,
  });
  // The slider stays where it was put. At the place of the rounded value, it would never leave it
  // in the small steps of the arrow keys.
  let slidTo: number | undefined;
  slide.addEventListener("input", () => {
    slidTo = rounded(valueAt(Number(slide.value) / STEPS, range, control.isLogarithmic));
    change(control, slidTo);
  });
  input.addEventListener("change", () => {
    const value = input.valueAsNumber;
    // What is no number goes back to what it was.
    change(control, Number.isFinite(value) ? Math.max(control.low, Math.min(control.high, value)) : control.default);
  });
  return {
    part: element("div", { class: "control" },
      element("label", { for: name }, control.label),
      element("span", { class: "number" }, input, element("span", { class: "unit" }, control.unit)), slide),
    set: (value) => {
      input.value = String(value);
      if (value !== slidTo) slide.value = String(Math.round(STEPS * share(value, range, control.isLogarithmic)));
      slide.setAttribute("aria-valuetext", `${value} ${control.unit}`.trim());
    },
  };
}
