/// A graph with its controls. It can have a second graph below the first one, along the same axis, a
/// plane of poles and zeros beside them, and what becomes of a step below that.

import { type Lines, makeChart } from "./chart.ts";
import { element, fillControls } from "./controls.ts";
import type { Curve, Graph, Values } from "./data.ts";
import { Plane } from "./plane.ts";

type Measure = (values: Values) => Promise<{ curves: Curve[]; note: string }>;

/// Fills a `<figure>` that has only a caption.
export function fillFigure(place: HTMLElement, graph: Graph, measure: Measure) {
  const id = `graph-${place.dataset.graph}`;
  place.id = id;
  const caption = place.querySelector("figcaption");
  if (!caption) throw new Error(`${id} has no caption`);
  caption.id = `${id}-caption`;

  const note = element("p", { class: "note" }, "Not computed yet");
  const { part: controls, values, back } = fillControls(id, graph.controls, update);
  const plane = graph.hasPlane ? new Plane() : undefined;
  const lines: Lines = {
    hidden: new Set(),
    toggle(name) {
      if (!lines.hidden.delete(name)) lines.hidden.add(name);
      for (const chart of charts) chart.hide(name);
    },
    point(name) {
      for (const chart of charts) chart.point(name);
    },
  };
  const { x, y, below, step } = graph;
  const charts = [
    makeChart({
      id,
      caption: caption.id,
      x,
      graphs: below
        ? [{ y, place: "graph", shape: 0.4 }, { y: below, place: "below", shape: 0.32 }]
        : [{ y, place: "graph", shape: 0.56 }],
      lines,
      ...(plane ? { beside: [plane.part], onCursor: (place) => plane.point(place) } : {}),
      ...(graph.controls.length > 0 ? { buttons: [back] } : {}),
    }),
    ...(step
      ? [makeChart({
        id: `${id}-step`,
        caption: caption.id,
        x: step.x,
        graphs: [{ y: step.y, place: "step", shape: 0.36 }],
        lines,
      })]
      : []),
  ];

  let latest = 0;
  async function update() {
    latest += 1;
    const mine = latest;
    place.dataset.state = "computing";
    try {
      const { curves, note: text } = await measure({ ...values });
      if (mine !== latest) return;
      place.dataset.state = "ready";
      note.textContent = text;
      plane?.show(curves, rateOf(values));
      for (const chart of charts) chart.show(curves);
    } catch (error) {
      if (mine !== latest) return;
      place.dataset.state = "failed";
      const reason = error instanceof Error ? error.message : String(error);
      note.textContent = `This graph could not be computed. ${reason}`;
    }
  }

  place.prepend(...(graph.controls.length > 0 ? [controls] : []), ...charts.map(({ part }) => part));
  place.append(note, ...charts.map(({ table }) => table));

  // Only what is close to being seen is computed.
  const seen = new IntersectionObserver((entries) => {
    if (!entries.some((entry) => entry.isIntersecting)) return;
    seen.disconnect();
    update();
  }, { rootMargin: "800px" });
  seen.observe(place);
}

/// The sample rate that a reader has chosen, such as "44.1 kHz", in hertz.
function rateOf({ rate }: Values): number {
  const kilohertz = Number.parseFloat(String(rate));
  if (!Number.isFinite(kilohertz)) throw new Error("A plane of poles and zeros needs a control for the sample rate");
  return 1_000 * kilohertz;
}
