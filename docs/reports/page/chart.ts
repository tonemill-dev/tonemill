/// One graph, or two along the same axis, with a cursor, a legend that reads the values there, buttons,
/// and the values as text.

import { button, element } from "./controls.ts";
import type { Axis, Curve } from "./data.ts";
import { Plot, colorOf } from "./plot.ts";
import { isTime, valueAt, written } from "./scale.ts";

/// The names of the lines that a reader has switched off, which all charts of a figure share.
export interface Lines {
  hidden: Set<string>;
  toggle: (name: string) => void;
  point: (name?: string) => void;
}

export interface Parts {
  /// Begins the ids of its elements.
  id: string;
  /// The id of what describes it.
  caption: string;
  x: Axis;
  /// From above, each with its height for each pixel of its width.
  graphs: { y: Axis; place: Curve["place"]; shape: number }[];
  lines: Lines;
  /// What else stands beside it and among its buttons.
  beside?: Element[];
  buttons?: Element[];
  onCursor?: (place: number) => void;
}

export function makeChart({ id, caption, x, graphs, lines, beside = [], buttons = [], onCursor }: Parts) {
  const title = graphs.map(({ y }, index) => (index === 0 ? y.label : y.label.toLowerCase())).join(" and ");
  /// The upper one leads: the others show the same part of the axis.
  const panels = graphs.map(({ y, place, shape }, index) => {
    const surface = element("div", { class: "surface" });
    surface.style.setProperty("--shape", String(shape));
    return { axis: y, place, surface, plot: new Plot(surface, { x, y }, shape, index === graphs.length - 1) };
  });
  const lead = (panels[0] as (typeof panels)[0]).plot;
  const surfaces = panels.flatMap(({ axis, surface }, index) =>
    index === 0 ? [surface] : [element("p", { class: "axis" }, unit(axis)), surface]);
  const cursor = element("div", {
    class: isTime(x) ? "plot over-time" : "plot",
    role: "slider",
    tabindex: 0,
    "aria-label": `${title}: cursor on the axis ${x.label.toLowerCase()}`,
    "aria-describedby": `${caption} ${id}-summary`,
    "aria-valuemin": 0,
    "aria-valuemax": 100,
    "aria-valuenow": 50,
  }, ...surfaces);
  const summary = element("p", { class: "unseen", id: `${id}-summary` });
  const legend = element("ul", { class: "legend" });
  const at = element("p", { class: "at" });
  const table = element("details", { class: "values" }, element("summary", {}, `${title} as a table`));

  const all = button("Show all", () => panels.forEach(({ plot }) => plot.showAll()));
  const closer = button("Zoom in", () => lead.zoom(0.5));
  const further = button("Zoom out", () => lead.zoom(2));
  const earlier = button("Earlier", () => lead.pan(-0.5));
  const later = button("Later", () => lead.pan(0.5));
  // Much of what a sample rate does to a filter lies up there.
  const isBroad = x.unit === "Hz" && x.isLogarithmic && x.low < 1_000 && x.high > 5_000;
  const top = button("From 1 kHz", () => lead.showFrom(1_000));

  let isDrawing = false;
  let names: { name: string; entry: Element; value: HTMLElement; curves: Curve[] }[] = [];
  function show(curves: Curve[]) {
    // Until all of them have their lines, none follows another.
    isDrawing = true;
    const drawn = curves.filter(({ place }) => panels.some((panel) => panel.place === place));
    for (const { place, plot } of panels) plot.show(drawn.filter((curve) => curve.place === place), drawn);
    isDrawing = false;
    follow(lead);
    closer.disabled = false;
    showLegend(drawn);
    describe();
    showCursor();
  }

  function follow(plot: Plot) {
    for (const other of panels) if (other.plot !== plot) other.plot.follow(plot);
  }

  function hide(name: string) {
    const isHidden = lines.hidden.has(name);
    for (const { plot } of panels) plot.hide(name, isHidden);
    for (const line of names) if (line.name === name) line.entry.setAttribute("aria-pressed", String(!isHidden));
  }
  function point(name?: string) {
    for (const { plot } of panels) plot.point(name);
  }
  /// Lines of the same name share a place in the legend.
  function showLegend(curves: Curve[]) {
    const byName = Map.groupBy(curves, (curve) => curve.name);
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
      key.style.setProperty("color", `var(${colorOf(ink)})`);
      const value = element("span", { class: "value" });
      const entry = element("button", { type: "button", title: "Show or hide this line" },
        key, element("span", { class: "name" }, name), value);
      entry.addEventListener("click", () => lines.toggle(name));
      entry.addEventListener("pointerenter", () => lines.point(name));
      entry.addEventListener("pointerleave", () => lines.point());
      names.push({ name, entry, value, curves });
      legend.append(element("li", {}, entry));
    }
    for (const { name } of names) hide(name);
  }

  /// What a name has in one of the graphs, unless several lines there share it.
  const only = (curves: Curve[], place: Curve["place"]) => {
    const own = curves.filter((curve) => curve.place === place);
    return own.length === 1 ? own[0] : undefined;
  };

  function showCursor() {
    const place = lead.at;
    const here = written(place, x, lead.view.x);
    at.textContent = x.unit === "" ? `${x.label} ${here}` : here;
    const spoken: string[] = [];
    for (const { name, value, curves } of names) {
      const found = panels.flatMap((panel) => {
        const curve = only(curves, panel.place);
        const height = curve && valueNear(curve, place);
        return height === undefined ? [] : [written(height, panel.axis, panel.plot.view.y)];
      });
      value.replaceChildren(...found.map((text) => element("span", {}, text)));
      if (found.length > 0 && !lines.hidden.has(name)) spoken.push(`${name} ${found.join(" and ")}`);
    }
    onCursor?.(place);
    cursor.setAttribute("aria-valuenow", String(Math.round(100 * lead.cursor)));
    cursor.setAttribute("aria-valuetext", `${at.textContent}: ${spoken.join(", ")}`);
  }

  function describe() {
    const seen = lead.view.x;
    all.disabled = !panels.some(({ plot }) => plot.isZoomed);
    further.disabled = all.disabled;
    top.disabled = lead.isFrom(1_000);
    const { before, after } = lead.hasMore;
    earlier.disabled = !before;
    later.disabled = !after;
    cursor.classList.toggle("has-more", before || after);
    const described = panels.flatMap(({ axis, place, plot }) => [
      `${axis.label} by ${x.label.toLowerCase()}, seen from ${written(seen[0], x, seen)} to ${written(seen[1], x, seen)}`,
      ...names.flatMap(({ name, curves }) => {
        const curve = only(curves, place);
        const count = curves.filter((curve) => curve.place === place).length;
        if (!curve) return count > 0 ? [`${name} (${count} lines)`] : [];
        const numbers = curve.y.filter((value) => value !== null);
        const [low, high] = [Math.min(...numbers), Math.max(...numbers)];
        return [`${name}, from ${written(low, axis, plot.view.y)} to ${written(high, axis, plot.view.y)}`];
      }),
    ]);
    const keys = isTime(x)
      ? "Arrow keys move the cursor, and beyond an end also the view. Plus and minus zoom, and 0 shows all"
      : "Arrow keys move the cursor, plus and minus zoom, and 0 shows all";
    summary.textContent = `${described.join(". ")}. ${keys}.`;
    if (table.open) fillTable();
  }

  function fillTable() {
    const seen = lead.view.x;
    const columns = panels.flatMap(({ axis, place, plot }) =>
      names.flatMap(({ name, curves }) => {
        const curve = only(curves, place);
        const title = panels.length > 1 ? `${name}, ${axis.label.toLowerCase()}` : name;
        return curve ? [{ title, curve, axis, y: plot.view.y }] : [];
      }));
    const head = element("tr", {}, element("th", { scope: "col" }, x.label),
      ...columns.map(({ title }) => element("th", { scope: "col" }, title)));
    const rows = Array.from({ length: 25 }, (_, index) => {
      const place = valueAt(index / 24, seen, x.isLogarithmic);
      return element("tr", {}, element("th", { scope: "row" }, written(place, x, seen)),
        ...columns.map(({ curve, axis, y }) => {
          const value = valueNear(curve, place);
          return element("td", {}, value === undefined ? "" : written(value, axis, y));
        }));
    });
    const made = element("div", { class: "scroll", tabindex: 0, role: "region", "aria-label": `${title} as a table` },
      element("table", {}, element("thead", {}, head), element("tbody", {}, ...rows)));
    table.replaceChildren(table.firstElementChild as Element, made);
  }

  for (const { plot } of panels) {
    const moved = (then: () => void) => () => {
      if (isDrawing) return;
      follow(plot);
      then();
    };
    plot.onCursor = moved(showCursor);
    plot.onView = moved(() => {
      describe();
      showCursor();
    });
  }
  table.addEventListener("toggle", () => {
    if (table.open) fillTable();
  });
  cursor.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const stride = event.shiftKey ? 0.1 : 0.01;
    const actions: Record<string, () => void> = {
      ArrowLeft: () => lead.moveCursor(lead.cursor - stride),
      ArrowDown: () => lead.moveCursor(lead.cursor - stride),
      ArrowRight: () => lead.moveCursor(lead.cursor + stride),
      ArrowUp: () => lead.moveCursor(lead.cursor + stride),
      PageDown: () => lead.moveCursor(lead.cursor - 0.1),
      PageUp: () => lead.moveCursor(lead.cursor + 0.1),
      Home: () => lead.moveCursor(0),
      End: () => lead.moveCursor(1),
      "+": () => lead.zoom(0.5),
      "=": () => lead.zoom(0.5),
      "-": () => lead.zoom(2),
      0: () => all.click(),
    };
    const action = actions[event.key];
    if (!action) return;
    event.preventDefault();
    action();
  });

  const own = [closer, further, ...(isTime(x) ? [earlier, later] : []), ...(isBroad ? [top] : []), all];
  for (const button of own) button.disabled = true;
  const [withMouse, withFinger] = isTime(x)
    ? ["Zoomed in, drag to move along time.", "Zoomed in, drag to move along time. Tap to read a value."]
    : ["Drag across a part to zoom into it.", "Drag to read values."];
  const part = element("div", { class: "chart" },
    element("div", { class: "graph" },
      element("div", { class: "drawing" },
        element("p", { class: "axis" }, unit((panels[0] as (typeof panels)[0]).axis)),
        cursor,
        element("p", { class: "axis across" }, unit(x))),
      element("div", { class: "side" }, at, legend, ...beside)),
    element("div", { class: "buttons", role: "group", "aria-label": title }, ...own, ...buttons,
      element("span", { class: "hint with-mouse" }, withMouse), element("span", { class: "hint with-finger" }, withFinger)),
    summary);
  return { part, table, show, hide, point };
}

function unit({ label, unit }: Axis): string {
  return unit === "" ? label : `${label} in ${unit === "°" ? "degrees" : unit}`;
}

/// The value of a line at a place, if it reaches that far.
function valueNear(curve: Curve, at: number): number | undefined {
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
