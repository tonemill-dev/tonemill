/// Brings the figures of a report to life. A page calls it with what the program has written, and
/// with the drawing of its signal path.

import "./style.css";
import { element } from "./controls.ts";
import { type Cost, type Curve, type Graph, type Measured, type Path, request, sounds } from "./data.ts";
import { fillDiagram } from "./diagram.ts";
import { compute } from "./engine.ts";
import { fillFigure } from "./figure.ts";
import { fillPlayer } from "./player.ts";
import terms from "./terms.json" with { type: "json" };

export async function show(measured: Measured, cost: Cost, path: Path) {
  for (const list of document.querySelectorAll<HTMLElement>("ul[data-terms]")) fillTerms(list);
  // The numbers of the graphs are drawn, so their font has to be there first.
  await Promise.all([document.fonts.load('12px "B612"'), document.fonts.load('16px "STIX Two Text"')]);

  for (const place of document.querySelectorAll<HTMLElement>("figure[data-path]")) fillDiagram(place, path);
  for (const place of document.querySelectorAll<HTMLElement>("figure[data-comparison]")) {
    const name = place.dataset.comparison ?? "";
    const comparison = measured.comparisons[name];
    if (!comparison) throw new Error(`The report has no sound called ${name}`);
    fillPlayer(place, comparison, async (values) =>
      sounds((await compute(name, request(measured.report, name, values))).printed),
    );
  }
  for (const place of document.querySelectorAll<HTMLElement>("figure[data-graph]")) {
    const name = place.dataset.graph ?? "";
    const graph = measured.graphs[name];
    if (!graph) throw new Error(`The report measures no graph called ${name}`);
    fillFigure(place, graph, async (values) => {
      const known = stored(graph, name, measured, cost);
      if (known) return known;
      const { printed, ms } = await compute(name, request(measured.report, name, values));
      const curves = JSON.parse(new TextDecoder().decode(printed)) as Curve[];
      return { curves, note: `Computed on this device in ${Math.max(1, Math.round(ms))} ms.` };
    });
  }
  followContents();
}

function stored(graph: Graph, name: string, measured: Measured, cost: Cost): { curves: Curve[]; note: string } | undefined {
  switch (graph.source) {
    case "live":
      return undefined;
    case "stored":
      return {
        curves: measured.curves[name] ?? [],
        note: "Stored: computed ahead of time by the same program, because it takes some seconds.",
      };
    case "timed":
      return { curves: cost.curves[name] ?? [], note: `Stored: timed on ${cost.machine}.` };
  }
}

/// Explains the words that a list names, separated by semicolons.
function fillTerms(list: HTMLElement) {
  for (const name of (list.dataset.terms ?? "").split(";").map((name) => name.trim())) {
    const text = (terms as Record<string, string>)[name];
    if (!text) throw new Error(`No term is called ${name}`);
    list.append(element("li", {}, element("b", {}, name), `: ${text}`));
  }
}

/// Marks in the contents which section is being read.
function followContents() {
  const links = new Map(
    [...document.querySelectorAll<HTMLAnchorElement>("nav a[href^='#']")].map((link) => [link.hash.slice(1), link]),
  );
  const sections = [...links.keys()].flatMap((id) => document.getElementById(id) ?? []);
  const mark = () => {
    const current = sections.findLast((section) => section.getBoundingClientRect().top < 0.35 * innerHeight);
    for (const [id, link] of links) {
      if (id === current?.id) link.setAttribute("aria-current", "true");
      else link.removeAttribute("aria-current");
    }
  };
  addEventListener("scroll", mark, { passive: true });
  mark();
}
