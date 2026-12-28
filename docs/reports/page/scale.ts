/// Where the lines and the numbers of an axis go, and how a value is written.

import type { Axis, Curve } from "./data.ts";

export type Range = [low: number, high: number];

/// How far along a range a value lies, from 0 to 1, and back.
export function share(value: number, [low, high]: Range, isLogarithmic: boolean): number {
  return isLogarithmic ? Math.log(value / low) / Math.log(high / low) : (value - low) / (high - low);
}

export function valueAt(part: number, [low, high]: Range, isLogarithmic: boolean): number {
  return isLogarithmic ? low * (high / low) ** part : low + (high - low) * part;
}

/// The next of the numbers 1, 2 and 5 and their multiples of ten.
export function step(size: number): number {
  const decade = 10 ** Math.floor(Math.log10(size));
  const rest = size / decade;
  return decade * (rest <= 1 ? 1 : rest <= 2 ? 2 : rest <= 5 ? 5 : 10);
}

/// The lines of the paper: strong ones that can have a number, and faint ones between them.
export function rulings(range: Range, isLogarithmic: boolean, most: number): { strong: number[]; faint: number[] } {
  const [low, high] = range;
  if (isLogarithmic && high / low > 6) {
    const strong: number[] = [];
    const faint: number[] = [];
    for (let decade = 10 ** Math.floor(Math.log10(low)); decade <= high; decade *= 10) {
      for (let digit = 1; digit < 10; digit += 1) {
        const value = Number((digit * decade).toPrecision(3));
        if (value < low * 0.9999 || value > high * 1.0001) continue;
        (digit === 1 || digit === 2 || digit === 5 ? strong : faint).push(value);
      }
    }
    return { strong, faint };
  }
  const wide = step((high - low) / most);
  const narrow = wide / (String(wide).includes("2") ? 4 : 5);
  const multiples = (of: number) => {
    const first = Math.ceil(low / of - 1e-6);
    const last = Math.floor(high / of + 1e-6);
    return Array.from({ length: last - first + 1 }, (_, index) => (first + index) * of);
  };
  const strong = multiples(wide);
  const isStrong = (value: number) => Math.abs(value / wide - Math.round(value / wide)) < 1e-6;
  return { strong, faint: multiples(narrow).filter((value) => !isStrong(value)) };
}

function digits(value: number, count: number): string {
  // A value that rounds to zero has no sign.
  const text = value.toFixed(count).replace(/^-(?=[0.]*$)/, "");
  return text.replace("-", "−");
}

/// A number beside the axis, as short as it can be.
export function mark(value: number, unit: string): string {
  if (unit === "Hz" && Math.abs(value) >= 1000) return `${Number((value / 1000).toPrecision(5))}k`;
  return String(Number(value.toPrecision(6))).replace("-", "−");
}

/// A value for reading, with as many digits as make sense in what is seen of the axis.
export function written(value: number, axis: Pick<Axis, "unit" | "isLogarithmic">, range: Range): string {
  let text: string;
  let { unit } = axis;
  if (unit === "Hz" && !axis.isLogarithmic) {
    // Such an axis shows single tones side by side.
    text = digits(value, 0);
  } else if (unit === "Hz" && value >= 1000) {
    text = digits(value / 1000, 2);
    unit = "kHz";
  } else if (axis.isLogarithmic) {
    text = String(Number(value.toPrecision(3)));
  } else {
    const seen = range[1] - range[0];
    text = digits(value, seen > 60 ? 1 : seen > 6 ? 2 : 3);
  }
  const space = unit === "" || unit === "°" || unit === "%" ? "" : " ";
  return text + space + unit;
}

/// What is seen at first. Along the lines, the axis ends where they end. Across, it grows with what
/// a reader sets, up to three times its size, so that a cut that falls forever does not hide
/// everything else. `all` are the lines that share the axis along them.
export function firstView(x: Axis, y: Axis, curves: Curve[], all = curves): { x: Range; y: Range } {
  const last = Math.max(...all.map((curve) => curve.x.at(-1) ?? x.low));
  const across: Range = [x.low, Math.min(x.high, last)];
  if (y.isLogarithmic || y.isFixed) return { x: across, y: [y.low, y.high] };
  let [lowest, highest] = [y.low, y.high];
  for (const curve of curves) {
    for (const [index, value] of curve.y.entries()) {
      const at = curve.x[index] as number;
      if (value === null || at < across[0] || at > across[1]) continue;
      lowest = Math.min(lowest, value);
      highest = Math.max(highest, value);
    }
  }
  const size = y.high - y.low;
  const grown = (value: number, end: number) =>
    value === end ? end : end + Math.max(-size, Math.min(size, 1.05 * (value - end)));
  return { x: across, y: [grown(lowest, y.low), grown(highest, y.high)] };
}
