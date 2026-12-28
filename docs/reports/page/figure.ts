/// A graph with its controls, its legend and its values as text. It can have a second graph below the
/// first one, along the same axis, and a plane of poles and zeros beside them.

import { button, element, fillControls } from "./controls.ts";
import type { Axis, Curve, Graph, Values } from "./data.ts";
import { Plane } from "./plane.ts";
import { Plot, colorOf } from "./plot.ts";
import { valueAt, written } from "./scale.ts";

type Measure = (values: Values) => Promise<{ curves: Curve[]; note: string }>;

/// Fills a `<figure>` that has only a caption.
export function fillFigure(place: HTMLElement, graph: Graph, measure: Measure) {
  const id = `graph-${place.dataset.graph}`;
  place.id = id;
  const caption = place.querySelector("figcaption");
  if (!caption) throw new Error(`${id} has no caption`);
  caption.id = `${id}-caption`;

  /// The upper one leads: the others show the same part of the axis.
  const panels = (graph.below ? [graph.y, graph.below] : [graph.y]).map((axis, index, all) => {
    const surface = element("div", { class: "surface" });
    const shape = all.length === 1 ? 0.56 : index === 0 ? 0.4 : 0.32;
    surface.style.setProperty("--shape", String(shape));
    const place: Curve["place"] = index === 0 ? "graph" : "below";
    return { axis, place, surface, plot: new Plot(surface, { x: graph.x, y: axis }, shape, index === all.length - 1) };
  });
  const lead = (panels[0] as (typeof panels)[0]).plot;
  const plane = graph.hasPlane ? new Plane() : undefined;
  const surfaces = panels.flatMap(({ axis, surface }, index) =>
    index === 0 ? [surface] : [element("p", { class: "axis" }, unit(axis)), surface]);
  const cursor = element("div", {
    class: "plot",
    role: "slider",
    tabindex: 0,
    "aria-label": `Cursor on the axis ${graph.x.label.toLowerCase()}`,
    "aria-describedby": `${id}-caption ${id}-summary`,
    "aria-valuemin": 0,
    "aria-valuemax": 100,
    "aria-valuenow": 50,
  }, ...surfaces);
  const summary = element("p", { class: "unseen", id: `${id}-summary` });
  const legend = element("ul", { class: "legend" });
  const at = element("p", { class: "at" });
  const note = element("p", { class: "note" }, "Not computed yet");
  const table = element("details", { class: "values" }, element("summary", {}, "Values as a table"));

  const { part: controls, values, back } = fillControls(id, graph.controls, update);
  const all = button("Show all", () => panels.forEach(({ plot }) => plot.showAll()));
  const closer = button("Zoom in", () => lead.zoom(0.5));
  const further = button("Zoom out", () => lead.zoom(2));
  // Much of what a sample rate does to a filter lies up there.
  const isBroad = graph.x.unit === "Hz" && graph.x.isLogarithmic && graph.x.low < 1_000 && graph.x.high > 5_000;
  const top = button("From 1 kHz", () => lead.showFrom(1_000));

  let latest = 0;
  async function update() {
    latest += 1;
    const mine = latest;
    place.dataset.state = "computing";
    try {
      const result = await measure({ ...values });
      if (mine !== latest) return;
      place.dataset.state = "ready";
      note.textContent = result.note;
      draw(result.curves);
    } catch (error) {
      if (mine !== latest) return;
      place.dataset.state = "failed";
      const reason = error instanceof Error ? error.message : String(error);
      note.textContent = `This graph could not be computed. ${reason}`;
    }
  }

  let isDrawing = false;
  function draw(curves: Curve[]) {
    // Until all of them have their lines, none follows another.
    isDrawing = true;
    const drawn = curves.filter(({ place }) => panels.some((panel) => panel.place === place));
    for (const { place, plot } of panels) plot.show(drawn.filter((curve) => curve.place === place), drawn);
    isDrawing = false;
    follow(lead);
    plane?.show(curves, rateOf(values));
    showLegend(drawn);
    describe();
    showCursor();
  }

  function follow(plot: Plot) {
    for (const other of panels) if (other.plot !== plot) other.plot.follow(plot);
  }

  /// Lines of the same name share a place in the legend.
  let names: { name: string; value: HTMLElement; curves: Curve[] }[] = [];
  const hidden = new Set<string>();
  function hide(name: string) {
    for (const { plot } of panels) plot.hide(name, hidden.has(name));
  }
  function point(name?: string) {
    for (const { plot } of panels) plot.point(name);
  }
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
      const entry = element("button", { type: "button", "aria-pressed": "true", title: "Show or hide this line" },
        key, element("span", { class: "name" }, name), value);
      entry.addEventListener("click", () => {
        if (!hidden.delete(name)) hidden.add(name);
        entry.setAttribute("aria-pressed", String(!hidden.has(name)));
        hide(name);
      });
      entry.addEventListener("pointerenter", () => point(name));
      entry.addEventListener("pointerleave", () => point());
      entry.setAttribute("aria-pressed", String(!hidden.has(name)));
      hide(name);
      names.push({ name, value, curves });
      legend.append(element("li", {}, entry));
    }
  }

  /// What a name has in one of the graphs, unless several lines there share it.
  const only = (curves: Curve[], place: Curve["place"]) => {
    const own = curves.filter((curve) => curve.place === place);
    return own.length === 1 ? own[0] : undefined;
  };

  function showCursor() {
    const place = lead.at;
    const here = written(place, graph.x, lead.view.x);
    at.textContent = graph.x.unit === "" ? `${graph.x.label} ${here}` : here;
    const spoken: string[] = [];
    for (const { name, value, curves } of names) {
      const found = panels.flatMap((panel) => {
        const curve = only(curves, panel.place);
        const height = curve && valueNear(curve, place);
        return height === undefined ? [] : [written(height, panel.axis, panel.plot.view.y)];
      });
      value.replaceChildren(...found.map((text) => element("span", {}, text)));
      if (found.length > 0 && !hidden.has(name)) spoken.push(`${name} ${found.join(" and ")}`);
    }
    plane?.point(place);
    cursor.setAttribute("aria-valuenow", String(Math.round(100 * lead.cursor)));
    cursor.setAttribute("aria-valuetext", `${at.textContent}: ${spoken.join(", ")}`);
  }

  function describe() {
    const { x } = lead.view;
    all.disabled = !panels.some(({ plot }) => plot.isZoomed);
    further.disabled = all.disabled;
    top.disabled = lead.isFrom(1_000);
    const lines = panels.flatMap(({ axis, place, plot }) => [
      `${axis.label} by ${graph.x.label.toLowerCase()}, seen from ${written(x[0], graph.x, x)} to ${written(x[1], graph.x, x)}`,
      ...names.flatMap(({ name, curves }) => {
        const curve = only(curves, place);
        const count = curves.filter((curve) => curve.place === place).length;
        if (!curve) return count > 0 ? [`${name} (${count} lines)`] : [];
        const numbers = curve.y.filter((value) => value !== null);
        const [low, high] = [Math.min(...numbers), Math.max(...numbers)];
        return [`${name}, from ${written(low, axis, plot.view.y)} to ${written(high, axis, plot.view.y)}`];
      }),
    ]);
    summary.textContent = `${lines.join(". ")}. Arrow keys move the cursor, plus and minus zoom, and 0 shows all.`;
    if (table.open) fillTable();
  }

  function fillTable() {
    const { x } = lead.view;
    const columns = panels.flatMap(({ axis, place, plot }) =>
      names.flatMap(({ name, curves }) => {
        const curve = only(curves, place);
        const title = panels.length > 1 ? `${name}, ${axis.label.toLowerCase()}` : name;
        return curve ? [{ title, curve, axis, y: plot.view.y }] : [];
      }));
    const head = element("tr", {}, element("th", { scope: "col" }, graph.x.label),
      ...columns.map(({ title }) => element("th", { scope: "col" }, title)));
    const rows = Array.from({ length: 25 }, (_, index) => {
      const place = valueAt(index / 24, x, graph.x.isLogarithmic);
      return element("tr", {}, element("th", { scope: "row" }, written(place, graph.x, x)),
        ...columns.map(({ curve, axis, y }) => {
          const value = valueNear(curve, place);
          return element("td", {}, value === undefined ? "" : written(value, axis, y));
        }));
    });
    const made = element("div", { class: "scroll", tabindex: 0, role: "region", "aria-label": "Values as a table" },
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

  const drawing = element("div", { class: "drawing" },
    element("p", { class: "axis" }, unit(graph.y)), cursor, element("p", { class: "axis across" }, unit(graph.x)));
  const buttons = element("div", { class: "buttons" }, closer, further, ...(isBroad ? [top] : []), all, ...(graph.controls.length > 0 ? [back] : []));
  place.prepend(
    ...(graph.controls.length > 0 ? [controls] : []),
    element("div", { class: "graph" }, drawing, element("div", { class: "side" }, at, legend, ...(plane ? [plane.part] : []))),
    buttons, summary,
  );
  place.append(note, table);
  for (const button of [closer, further, top, all]) button.disabled = true;

  // Only what is close to being seen is computed.
  const seen = new IntersectionObserver((entries) => {
    if (!entries.some((entry) => entry.isIntersecting)) return;
    seen.disconnect();
    closer.disabled = false;
    update();
  }, { rootMargin: "800px" });
  seen.observe(place);
}

function unit({ label, unit }: Axis): string {
  return unit === "" ? label : `${label} in ${unit === "°" ? "degrees" : unit}`;
}

/// The sample rate that a reader has chosen, such as "44.1 kHz", in hertz.
function rateOf({ rate }: Values): number {
  const kilohertz = Number.parseFloat(String(rate));
  if (!Number.isFinite(kilohertz)) throw new Error("A plane of poles and zeros needs a control for the sample rate");
  return 1_000 * kilohertz;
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
