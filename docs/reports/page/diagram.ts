/// Draws the signal path of a node from a description, in one arrangement for wide pages and one for
/// phones.

import { element } from "./controls.ts";
import type { EdgeKind, Path, PathPart } from "./data.ts";

/// Below this width in pixels, the arrangement for phones is drawn.
const NARROW = 700;
const FONT = '12px "B612"';
const BOLD = 'bold 12px "B612"';
const LINE = 16;
/// Around the text of a part, and between parts.
const PADDING = 9;
const GAP = 26;

const KEYS: [EdgeKind | "slow" | "knob", string][] = [
  ["sound", "sound that comes out"],
  ["heard", "sound that a band listens to"],
  ["steers", "numbers that steer"],
  ["slow", "worked out once per control step"],
  ["knob", "controls that act here"],
];

interface Box {
  part: PathPart;
  left: number;
  top: number;
  width: number;
  height: number;
  title: string[];
  text: string[];
  controls: string[];
}

function drawn(name: string, properties: Record<string, string | number>, ...children: (Node | string)[]) {
  const made = document.createElementNS("http://www.w3.org/2000/svg", name);
  for (const [key, value] of Object.entries(properties)) made.setAttribute(key, String(value));
  made.append(...children);
  return made;
}

/// Fills a `<figure>` that has only a caption.
export function fillDiagram(place: HTMLElement, path: Path) {
  const caption = place.querySelector("figcaption");
  if (!caption) throw new Error("The diagram has no caption");
  caption.id = "path-caption";
  const surface = element("div", { class: "path" });
  const keys = KEYS.map(([kind, text]) => element("li", {}, key(kind), text));
  const list = path.parts.map((part) => element("li", {}, ...inWords(path, part)));
  place.prepend(surface, element("ul", { class: "keys" }, ...keys));
  place.append(element("details", { class: "values" }, element("summary", {}, "The diagram as text"),
    element("ol", {}, ...list)));

  let width = 0;
  new ResizeObserver(() => {
    // It has no width while nothing of the page is laid out.
    if (surface.clientWidth === width || surface.clientWidth === 0) return;
    width = surface.clientWidth;
    // The drawing has another height, which may not change while sizes are still being reported.
    requestAnimationFrame(() => surface.replaceChildren(draw(path, width)));
  }).observe(surface);
}

function key(kind: string): SVGElement {
  const sign = kind === "slow"
    ? drawn("rect", { class: "slow", x: 1, y: 1, width: 24, height: 12 })
    : kind === "knob" ? knob(13, 7) : drawn("path", { class: `edge ${kind}`, d: "M0 7H26" });
  return drawn("svg", { width: 26, height: 14, "aria-hidden": "true" }, sign);
}

/// How it goes on after a part, for those who do not see it.
function onward(path: Path, part: PathPart): string {
  const title = (name: string) => path.parts.find((part) => part.name === name)?.title ?? name;
  const next = path.edges.filter(({ from }) => from === part.name).map(({ to }) => title(to));
  return [
    ...(part.isSlow ? ["Once per control step."] : []),
    ...(next.length > 0 ? [`Goes to: ${next.join(", ")}.`] : ["The end of the path."]),
  ].join(" ");
}

function inWords(path: Path, part: PathPart): (Node | string)[] {
  const title = part.section ? element("a", { href: `#${part.section}` }, part.title) : element("b", {}, part.title);
  const text = part.text ? `: ${part.text}. ` : ". ";
  const controls = part.controls ? `Controls: ${part.controls.join(", ")}. ` : "";
  return [title, text, controls, onward(path, part)];
}

function draw(path: Path, width: number): SVGElement {
  const arrangement = width < NARROW ? "narrow" : "wide";
  const { boxes, height } = arrange(path, width, arrangement);
  const svg = drawn("svg", {
    width, height, viewBox: `0 0 ${width} ${height}`, role: "group", "aria-labelledby": "path-caption",
  });

  const slow = [...boxes.values()].filter(({ part }) => part.isSlow);
  if (slow.length > 0) {
    const margin = GAP / 2 - 2;
    const left = Math.max(0.5, Math.min(...slow.map((box) => box.left)) - margin);
    const top = Math.min(...slow.map((box) => box.top)) - margin;
    const right = Math.min(width - 0.5, Math.max(...slow.map((box) => box.left + box.width)) + margin);
    const bottom = Math.max(...slow.map((box) => box.top + box.height)) + margin;
    svg.append(drawn("rect", { class: "slow", x: left, y: top, width: right - left, height: bottom - top }));
  }
  const several = (name: string) => path.edges.filter(({ from }) => from === name).length > 1;
  // Sound that goes on is drawn last, over what branches off.
  const order: EdgeKind[] = ["heard", "steers", "sound"];
  for (const edge of path.edges.toSorted((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind))) {
    const [from, to] = [boxes.get(edge.from), boxes.get(edge.to)];
    if (!from || !to) throw new Error(`No part is called ${from ? edge.to : edge.from}`);
    svg.append(...line(from, to, edge.kind, arrangement === "wide", several(edge.from)));
  }
  for (const box of boxes.values()) svg.append(shape(path, box));
  return svg;
}

/// Finds a place for every part. A row is as high as its highest part, and a column with only inputs
/// and outputs is narrower than others.
function arrange(path: Path, width: number, arrangement: "wide" | "narrow") {
  const columns: number[] = [];
  for (const part of path.parts) {
    const [column] = part[arrangement];
    columns[column] = Math.max(columns[column] ?? 0, part.text || arrangement === "narrow" ? 1 : 0.62);
  }
  const unit = (width - GAP * (columns.length - 1) - 2) / columns.reduce((sum, share) => sum + share, 0);
  const lefts = columns.map((_, column) =>
    1 + columns.slice(0, column).reduce((sum, share) => sum + share * unit + GAP, 0));

  const rows: number[] = [];
  const boxes = new Map(path.parts.map((part): [string, Box] => {
    const [column, row] = part[arrangement];
    const whole = (columns[column] ?? 1) * unit;
    const room = whole - 2 * PADDING;
    const title = wrapped(part.title, room, BOLD);
    const text = part.text ? wrapped(part.text, room, FONT) : [];
    const controls = part.controls ? wrapped(part.controls.join(", "), room - 18, FONT) : [];
    const lines = title.length + text.length + controls.length;
    const height = LINE * lines + 2 * PADDING - 2 + (controls.length > 0 ? 5 : 0);
    // Inputs and outputs are as wide as their names.
    const own = part.text ? whole : Math.min(whole, measured(part.title, BOLD) + 2 * PADDING);
    rows[row] = Math.max(rows[row] ?? 0, height);
    const left = (lefts[column] ?? 0) + (whole - own) / 2;
    return [part.name, { part, left, top: 0, width: own, height, title, text, controls }];
  }));
  const tops = rows.map((_, row) => 13 + rows.slice(0, row).reduce((sum, height) => sum + height + GAP + 6, 0));
  for (const box of boxes.values()) {
    const row = box.part[arrangement][1];
    box.top = Math.round((tops[row] ?? 0) + ((rows[row] ?? 0) - box.height) / 2);
  }
  return { boxes, height: (tops.at(-1) ?? 0) + (rows.at(-1) ?? 0) + 13 };
}

/// A line from the edge of one part to that of another, with at most one corner. On a wide page the
/// sound goes to the right, so a line leaves to the side first, and on a phone downwards.
function line(from: Box, to: Box, kind: EdgeKind, isWide: boolean, isBranch: boolean): SVGElement[] {
  const HEAD = 7;
  const [x0, y0] = [from.left + from.width / 2, from.top + from.height / 2];
  const [x1, y1] = [to.left + to.width / 2, to.top + to.height / 2];
  const isAcross = from.part[isWide ? "wide" : "narrow"][1] === to.part[isWide ? "wide" : "narrow"][1];
  const isDown = from.part[isWide ? "wide" : "narrow"][0] === to.part[isWide ? "wide" : "narrow"][0];
  const hasCorner = !isAcross && !isDown;
  const leavesAcross = isAcross || (hasCorner && isWide);
  const arrivesAcross = isAcross || (hasCorner && !isWide);
  const [right, down] = [Math.sign(x1 - x0), Math.sign(y1 - y0)];

  const start = leavesAcross ? [x0 + (right * from.width) / 2, y0] : [x0, y0 + (down * from.height) / 2];
  const tip = arrivesAcross ? [x1 - (right * to.width) / 2, isAcross ? y0 : y1] : [isDown ? x0 : x1, y1 - (down * to.height) / 2];
  const [x, y] = tip as [number, number];
  const end = arrivesAcross ? [x - right * HEAD, y] : [x, y - down * HEAD];
  const corner = isWide ? [x1, y0] : [x0, y1];
  const points = hasCorner ? [start, corner, end] : [start, end];
  const head = arrivesAcross
    ? `M${x} ${y}l${-right * HEAD} -4.5v9z`
    : `M${x} ${y}l-4.5 ${-down * HEAD}h9z`;
  return [
    drawn("path", { class: `edge ${kind}`, d: `M${points.map((point) => point.join(" ")).join("L")}` }),
    drawn("path", { class: `head ${kind}`, d: head }),
    ...(hasCorner && isBranch ? [drawn("circle", { class: "head sound", cx: corner[0] ?? 0, cy: corner[1] ?? 0, r: 3.5 })] : []),
  ];
}

function shape(path: Path, box: Box): SVGElement {
  const { part, left, top, width, height } = box;
  const x = left + PADDING;
  let y = top + PADDING + 11;
  const lines = (all: string[], kind: string, indent = 0) =>
    all.map((words) => {
      // The space keeps the last word apart from the next line where the text is read as a whole.
      const made = drawn("text", { class: kind, x: x + indent, y }, `${words} `);
      y += LINE;
      return made;
    });
  const title = lines(box.title, "title");
  const text = lines(box.text, "text");
  y += 5;
  const controls = [
    ...(box.controls.length > 0 ? [knob(x + 6, y - 4)] : []),
    ...lines(box.controls, "acting", 18),
  ];
  // First what is seen, in the same words, and then what the lines say.
  const seen = [part.title, part.text, part.controls?.join(", ")].filter(Boolean).join(" ");
  const properties = { "aria-label": `${seen}. ${onward(path, part)}` };
  const children = [
    drawn("rect", { class: part.text ? "part" : "end", x: left, y: top, width, height, rx: part.text ? 3 : height / 2 }),
    ...title, ...text, ...controls,
  ];
  return part.section
    ? drawn("a", { ...properties, href: `#${part.section}` }, ...children)
    : drawn("g", { ...properties, role: "img" }, ...children);
}

function knob(x: number, y: number): SVGElement {
  return drawn("path", { class: "knob", d: `M${x - 5} ${y}a5 5 0 1 0 10 0a5 5 0 1 0 -10 0M${x} ${y}l3.4 -3.4` });
}

const measuring = document.createElement("canvas").getContext("2d");

function measured(text: string, font: string): number {
  if (!measuring) return 7 * text.length;
  measuring.font = font;
  return measuring.measureText(text).width;
}

/// Breaks a text into lines that fit into a width.
function wrapped(text: string, width: number, font: string): string[] {
  const lines: string[] = [];
  for (const word of text.split(" ")) {
    const longer = lines.length > 0 ? `${lines.at(-1)} ${word}` : word;
    if (lines.length > 0 && measured(longer, font) <= width) lines[lines.length - 1] = longer;
    else lines.push(word);
  }
  return lines;
}
